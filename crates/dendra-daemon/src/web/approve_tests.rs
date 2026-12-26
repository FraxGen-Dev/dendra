use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dendra_core::personal::{self, Op};
use dendra_core::proto::{Request, Response};

use super::{Server, Source};
use crate::hr::{CHANGED, Class, Item, Pending, Said, fingerprint};
use crate::session::Progress;

type Decided = (Vec<u32>, bool, Option<String>);

struct Fake {
    repo: PathBuf,
    calls: Mutex<Vec<Request>>,
    hr: Mutex<Vec<Decided>>,
}

fn pending() -> Pending {
    Pending {
        node_id: 7,
        base: "abc123".into(),
        level: "제안만".into(),
        items: vec![
            Item {
                no: 1,
                kind: "신설".into(),
                role: "고객 응대".into(),
                title: "고객 응대 담당".into(),
                reason: "문의가 늘었다".into(),
                class: Class::Widen,
                ask: Said::lit("권한을 넓힙니다"),
                path: "roles/고객 응대/role.md".into(),
                before: None,
                after: Some("# 고객 응대 담당\n- 권한: 메일 발송\n".into()),
                opinion: None,
                basis: Vec::new(),
            },
            Item {
                no: 2,
                kind: "폐지".into(),
                role: "옛 광고".into(),
                title: "옛 광고 담당".into(),
                reason: "끝났다".into(),
                class: Class::Remove,
                ask: Said::lit("역할을 지웁니다"),
                path: "roles/옛 광고/role.md".into(),
                before: Some("# 옛 광고 담당\n".into()),
                after: None,
                opinion: None,
                basis: Vec::new(),
            },
        ],
        refused: Vec::new(),
    }
}

fn rows() -> Vec<personal::Row> {
    serde_json::from_value(serde_json::json!([
        { "key": "d1a2b3", "id": "mcp:사내 위키", "where": "dendra", "agent": "claude", "kind": "mcp",
          "title": "사내 위키 (stdio)", "source": "~/.claude.json", "movable": "approval",
          "status": "pending", "no": 2, "masked": true },
        { "key": "d9f8e7", "id": "rule:말투", "where": "dendra", "agent": "claude", "kind": "rule",
          "title": "말투", "source": "~/.claude/CLAUDE.md", "movable": "now", "status": "active" },
        { "key": "g1a2b3", "id": "mcp:사내 위키", "where": "global", "agent": "claude", "kind": "mcp",
          "title": "사내 위키 (stdio)", "source": "~/.claude.json", "movable": "approval", "copied": true }
    ]))
    .unwrap()
}

impl Source for Fake {
    fn answer(&self, req: &Request) -> Response {
        self.calls.lock().unwrap().push(req.clone());
        match req {
            Request::KnowledgeShow => Response::Knowledge {
                path: Some(self.repo.to_string_lossy().into_owned()),
                hr: None,
                stale: false,
            },
            Request::Personal { op } => {
                let mut view = personal::View {
                    rows: rows(),
                    ..Default::default()
                };
                match op {
                    Op::List | Op::Show { .. } => {}
                    Op::Copy { keys } | Op::Off { keys } | Op::On { keys } => {
                        view.done = keys.iter().map(|k| format!("했음 {k}")).collect();
                    }
                    Op::Approve { nos, by } | Op::Reject { nos, by } => {
                        view.done = vec![format!("정함 {nos:?} ({by})")];
                    }
                }
                Response::Personal {
                    view: Box::new(view),
                }
            }
            other => panic!("승인 화면이 보내면 안 되는 요청: {other:?}"),
        }
    }

    fn send(
        &self,
        _: i64,
        _: &str,
        _: &dyn Fn(Progress),
        _: &(dyn Fn() -> bool + Sync),
    ) -> Response {
        panic!("승인은 모델을 부르지 않는다");
    }

    fn hr_pending(&self) -> Result<Option<Pending>, String> {
        Ok(Some(pending()))
    }

    fn hr_decide(&self, picks: &[(u32, String)], approve: bool, by: Option<&str>) -> Response {
        let p = pending();
        let same = picks.iter().all(|(n, fp)| {
            p.items
                .iter()
                .find(|i| i.no == *n)
                .is_some_and(|i| fingerprint(&p, i) == *fp)
        });
        if !same {
            return Response::Error {
                message: CHANGED.into(),
            };
        }
        let nos = picks.iter().map(|(n, _)| *n).collect();
        self.hr
            .lock()
            .unwrap()
            .push((nos, approve, by.map(str::to_string)));
        Response::Ok
    }
}

struct Repo(PathBuf);

impl Drop for Repo {
    fn drop(&mut self) {
        crate::scratch::clean(&self.0);
    }
}

fn repo(tag: &str) -> Repo {
    let dir = std::env::temp_dir()
        .join(format!("dendra 시험 승인 {} {tag}", std::process::id()))
        .join("지식 저장소");
    std::fs::create_dir_all(&dir).unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(&dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    git(&["init", "-q"]);
    git(&["config", "user.name", "김 민지"]);
    let top = dir.parent().unwrap().to_path_buf();
    assert!(top.starts_with(std::env::temp_dir()) && top != std::env::temp_dir());
    Repo(top)
}

fn start(r: &Repo) -> (Arc<Server>, Arc<Fake>) {
    let fake = Arc::new(Fake {
        repo: r.0.join("지식 저장소"),
        calls: Mutex::default(),
        hr: Mutex::default(),
    });
    let server = Server::start(Arc::clone(&fake) as Arc<dyn Source>).unwrap();
    (server, fake)
}

struct Got {
    status: u16,
    body: String,
}

fn send(port: u16, method: &str, path: &str, extra: &[&str], body: Option<&str>) -> Got {
    let mut t = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n");
    for e in extra {
        t.push_str(e);
        t.push_str("\r\n");
    }
    match body {
        Some(b) => t.push_str(&format!("Content-Length: {}\r\n\r\n{b}", b.len())),
        None if method != "GET" => t.push_str("Content-Length: 0\r\n\r\n"),
        None => t.push_str("\r\n"),
    }
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(t.as_bytes()).unwrap();
    let mut buf = Vec::new();
    let _ = s.read_to_end(&mut buf);
    let all = String::from_utf8(buf).unwrap();
    let (head, body) = all.split_once("\r\n\r\n").unwrap();
    Got {
        status: head.split(' ').nth(1).unwrap().parse().unwrap(),
        body: body.to_string(),
    }
}

fn login(server: &Server) -> (String, String) {
    let port = server.port;
    let token = server.gate.issue().unwrap();
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(
        format!(
            "GET /?t={token} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nSec-Fetch-Site: none\r\n\r\n"
        )
        .as_bytes(),
    )
    .unwrap();
    let mut buf = Vec::new();
    let _ = s.read_to_end(&mut buf);
    let all = String::from_utf8(buf).unwrap();
    let cookie = all
        .lines()
        .find_map(|l| l.strip_prefix("Set-Cookie: "))
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let key = all
        .split(r#"<meta name="dndr-key" content=""#)
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_string();
    (format!("Cookie: {cookie}"), format!("X-Dendra-Key: {key}"))
}

const JSON: &str = "Content-Type: application/json";

fn approvals(port: u16, w: &(String, String)) -> serde_json::Value {
    let g = send(port, "GET", "/api/approvals", &[&w.0, &w.1], None);
    assert_eq!(g.status, 200, "{}", g.body);
    serde_json::from_str(&g.body).unwrap()
}

#[test]
fn 승인_목록은_hr과_개인_설정_승인_대기를_읽기만_하고_승인자를_보인다() {
    let r = repo("목록");
    let (server, fake) = start(&r);
    let port = server.port;
    let w = login(&server);
    assert_eq!(
        send(port, "GET", "/api/approvals", &[&w.0], None).status,
        401
    );
    let v = approvals(port, &w);
    assert_eq!(v["by"], "김 민지", "{v}");
    let items = v["hr"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["role"], "고객 응대");
    assert_eq!(items[0]["class"], "Widen");
    assert_eq!(items[0]["fp"].as_str().unwrap().len(), 16);
    assert_ne!(items[0]["fp"], items[1]["fp"]);
    let p = v["personal"].as_array().unwrap();
    assert_eq!(p.len(), 1, "{v}");
    assert_eq!(p[0]["key"], "d1a2b3");
    assert!(fake.hr.lock().unwrap().is_empty(), "읽기만 했다");
    assert!(fake.calls.lock().unwrap().iter().all(|c| matches!(
        c,
        Request::KnowledgeShow | Request::Personal { op: Op::List }
    )));
}

#[test]
fn 승인_쓰기는_같은_문을_거친다() {
    let r = repo("문");
    let (server, fake) = start(&r);
    let port = server.port;
    let w = login(&server);
    let o = format!("Origin: http://127.0.0.1:{port}");
    let body = r#"{"approve":false,"items":[{"no":2,"fp":"0"}]}"#;
    for path in [
        "/api/hr/decide",
        "/api/personal/decide",
        "/api/personal/copy",
    ] {
        assert_eq!(
            send(port, "POST", path, &[&w.0, &w.1, JSON], Some(body)).status,
            403,
            "{path}"
        );
        assert_eq!(
            send(
                port,
                "POST",
                path,
                &[&w.0, &w.1, JSON, "Origin: http://127.0.0.1:1"],
                Some(body)
            )
            .status,
            403,
            "{path}"
        );
        assert_eq!(
            send(
                port,
                "POST",
                path,
                &[&w.0, &w.1, JSON, &o, "Sec-Fetch-Site: cross-site"],
                Some(body)
            )
            .status,
            403,
            "{path}"
        );
        assert_eq!(
            send(port, "POST", path, &[&w.0, JSON, &o], Some(body)).status,
            401,
            "{path}"
        );
        assert_eq!(
            send(
                port,
                "POST",
                path,
                &[&w.0, &w.1, &o, "Content-Type: text/plain"],
                Some(body)
            )
            .status,
            415,
            "{path}"
        );
        let g = send(port, "GET", path, &[&w.0, &w.1], None);
        assert!(matches!(g.status, 404 | 405), "{path} {}", g.status);
    }
    for (path, b) in [
        (
            "/api/hr/decide",
            r#"{"approve":false,"items":[{"no":2,"fp":"0"}],"by":"대표"}"#,
        ),
        (
            "/api/hr/decide",
            r#"{"approve":false,"items":[{"no":2,"fp":"0","model":"x"}]}"#,
        ),
        (
            "/api/personal/decide",
            r#"{"approve":false,"items":[{"no":2,"key":"d1a2b3"}],"by":"대표"}"#,
        ),
        ("/api/personal/copy", r#"{"keys":["g1a2b3"],"by":"대표"}"#),
        ("/api/personal/copy", r#"{"keys":["../x"]}"#),
        ("/api/personal/copy", r#"{"keys":[]}"#),
        ("/api/hr/decide", r#"{"approve":false,"items":[]}"#),
    ] {
        let g = send(port, "POST", path, &[&w.0, &w.1, JSON, &o], Some(b));
        assert_eq!(g.status, 400, "{path} {b}: {}", g.body);
    }
    assert!(fake.hr.lock().unwrap().is_empty());
    assert!(!fake.calls.lock().unwrap().iter().any(|c| matches!(
        c,
        Request::Personal {
            op: Op::Approve { .. } | Op::Reject { .. } | Op::Copy { .. }
        }
    )));
}

#[test]
fn 수락은_직접_친_수락_글과_화면에_보인_변경이어야_하고_승인자는_서버가_채운다() {
    let r = repo("수락");
    let (server, fake) = start(&r);
    let port = server.port;
    let w = login(&server);
    let o = format!("Origin: http://127.0.0.1:{port}");
    let post = |path: &str, b: &serde_json::Value| {
        send(
            port,
            "POST",
            path,
            &[&w.0, &w.1, JSON, &o],
            Some(&b.to_string()),
        )
    };
    let v = approvals(port, &w);
    let fp1 = v["hr"]["items"][0]["fp"].as_str().unwrap().to_string();
    let fp2 = v["hr"]["items"][1]["fp"].as_str().unwrap().to_string();
    let pick = serde_json::json!([{ "no": 1, "fp": fp1 }]);
    for confirm in [
        None,
        Some("수 락"),
        Some("수락 "),
        Some("승인"),
        Some("yes"),
        Some(""),
    ] {
        let mut b = serde_json::json!({ "approve": true, "items": pick });
        if let Some(c) = confirm {
            b["confirm"] = c.into();
        }
        let g = post("/api/hr/decide", &b);
        assert_eq!(g.status, 400, "{confirm:?}: {}", g.body);
        assert!(g.body.contains("직접 쳐야"), "{}", g.body);
    }
    for items in [
        serde_json::json!([{ "no": 1, "fp": fp2 }]),
        serde_json::json!([{ "no": 3, "fp": fp1 }]),
    ] {
        let g = post(
            "/api/hr/decide",
            &serde_json::json!({ "approve": true, "items": items, "confirm": "수락" }),
        );
        assert_eq!(g.status, 409, "{}", g.body);
    }
    assert!(
        fake.hr.lock().unwrap().is_empty(),
        "거절한 요청은 반영하지 않는다"
    );
    let g = post(
        "/api/hr/decide",
        &serde_json::json!({ "approve": true, "items": pick, "confirm": "수락" }),
    );
    assert_eq!(g.status, 200, "{}", g.body);
    let g = post(
        "/api/hr/decide",
        &serde_json::json!({ "approve": false, "items": [{ "no": 2, "fp": fp2 }] }),
    );
    assert_eq!(g.status, 200, "{}", g.body);
    assert_eq!(
        *fake.hr.lock().unwrap(),
        vec![
            (vec![1], true, Some("김 민지".to_string())),
            (vec![2], false, Some("김 민지".to_string())),
        ]
    );

    let g = post(
        "/api/personal/decide",
        &serde_json::json!({ "approve": true, "items": [{ "no": 2, "key": "d1a2b3" }] }),
    );
    assert_eq!(g.status, 400, "{}", g.body);
    for item in [
        serde_json::json!({ "no": 2, "key": "d9f8e7" }),
        serde_json::json!({ "no": 3, "key": "d1a2b3" }),
    ] {
        let g = post(
            "/api/personal/decide",
            &serde_json::json!({ "approve": true, "items": [item], "confirm": "수락" }),
        );
        assert_eq!(g.status, 409, "{}", g.body);
    }
    let g = post(
        "/api/personal/decide",
        &serde_json::json!({ "approve": true, "items": [{ "no": 2, "key": "d1a2b3" }], "confirm": "수락" }),
    );
    assert_eq!(g.status, 200, "{}", g.body);
    assert!(g.body.contains("정함 [2] (김 민지)"), "{}", g.body);
    let g = post(
        "/api/personal/decide",
        &serde_json::json!({ "approve": false, "items": [{ "no": 2, "key": "d1a2b3" }] }),
    );
    assert_eq!(g.status, 200, "{}", g.body);
    let calls = fake.calls.lock().unwrap();
    let decided: Vec<&Request> = calls
        .iter()
        .filter(|c| {
            matches!(
                c,
                Request::Personal {
                    op: Op::Approve { .. } | Op::Reject { .. }
                }
            )
        })
        .collect();
    assert_eq!(
        decided,
        vec![
            &Request::Personal {
                op: Op::Approve {
                    nos: vec![2],
                    by: "김 민지".into()
                }
            },
            &Request::Personal {
                op: Op::Reject {
                    nos: vec![2],
                    by: "김 민지".into()
                }
            },
        ]
    );
}

#[test]
fn 개인_설정은_보기_옮기기_빼기_되살리기만_열려_있다() {
    let r = repo("개인");
    let (server, fake) = start(&r);
    let port = server.port;
    let w = login(&server);
    let o = format!("Origin: http://127.0.0.1:{port}");
    let g = send(port, "GET", "/api/personal", &[&w.0, &w.1], None);
    assert_eq!(g.status, 200, "{}", g.body);
    let g = send(
        port,
        "GET",
        "/api/personal/item?key=d9f8e7",
        &[&w.0, &w.1],
        None,
    );
    assert_eq!(g.status, 200, "{}", g.body);
    for bad in [
        "/api/personal/item?key=..%2F",
        "/api/personal/item",
        "/api/personal/item?key=",
    ] {
        assert_eq!(
            send(port, "GET", bad, &[&w.0, &w.1], None).status,
            400,
            "{bad}"
        );
    }
    for (path, op) in [
        ("/api/personal/copy", "copy"),
        ("/api/personal/off", "off"),
        ("/api/personal/on", "on"),
    ] {
        let g = send(
            port,
            "POST",
            path,
            &[&w.0, &w.1, JSON, &o],
            Some(r#"{"keys":["g1a2b3","d9f8e7"]}"#),
        );
        assert_eq!(g.status, 200, "{op}: {}", g.body);
        assert!(g.body.contains("했음 g1a2b3"), "{}", g.body);
    }
    for path in [
        "/api/personal/approve",
        "/api/personal/reject",
        "/api/personal",
        "/api/hr",
    ] {
        let g = send(
            port,
            "POST",
            path,
            &[&w.0, &w.1, JSON, &o],
            Some(r#"{"keys":["d1a2b3"]}"#),
        );
        assert_eq!(g.status, 404, "{path}: {}", g.body);
    }
    let calls = fake.calls.lock().unwrap();
    assert!(calls.contains(&Request::Personal {
        op: Op::Show {
            key: "d9f8e7".into()
        }
    }));
    assert!(calls.contains(&Request::Personal {
        op: Op::Copy {
            keys: vec!["g1a2b3".into(), "d9f8e7".into()]
        }
    }));
    assert!(calls.contains(&Request::Personal {
        op: Op::Off {
            keys: vec!["g1a2b3".into(), "d9f8e7".into()]
        }
    }));
}

#[test]
fn 승인_화면_파일은_data로_innerhtml을_쓰지_않는다() {
    let js = super::page("/approvals.js").unwrap().1;
    for bad in [
        "innerHTML",
        "outerHTML",
        "insertAdjacentHTML",
        "document.write",
        "eval(",
        "new Function",
    ] {
        assert!(!js.contains(bad), "approvals.js에 {bad}");
    }
    for bad in ["http://", "https://", "@import"] {
        assert!(!js.contains(bad), "approvals.js에 {bad}");
    }
    for need in [
        "'paste'",
        "'drop'",
        "beforeinput",
        "startsWith('insertFrom')",
        "insertReplacementText",
    ] {
        assert!(js.contains(need), "approvals.js에 {need}가 없다");
    }
    let html = super::page("/").unwrap().1;
    assert!(html.contains(r#"<script src="/approvals.js" defer></script>"#));
    assert!(html.contains(
        r#"id="appr-nav" type="button" class="navrow" aria-controls="approvals" hidden"#
    ));
    assert!(html.contains(r#"id="personal" class="pset" aria-label="개인 설정" hidden"#));
}

#[test]
fn 완료_단추_이름은_하나이고_영어_화면은_영어_따옴표다() {
    let app = include_str!("page/app.js");
    let appr = include_str!("page/approvals.js");
    assert!(app.contains("case '완료': return moveTo(to);"));
    assert!(!app.contains("완료로 닫기"));
    assert!(appr.contains(
        "return window.DENDRA_LANG === 'en' ? v.replace(/「/g, '\\u201c').replace(/」/g, '\\u201d') : v;"
    ));
    assert!(appr.contains("el('span', {}, shownQuotes(it.ask))"));
    assert!(appr.contains("shownQuotes(webText(r.what) + ': ' + webText(r.why))"));
}
