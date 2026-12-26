#[path = "../../dendra-core/src/scratch.rs"]
mod scratch;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

struct TempRoot(PathBuf);

impl Drop for TempRoot {
    fn drop(&mut self) {
        crate::scratch::clean(&self.0);
    }
}

fn temp_root(name: &str) -> TempRoot {
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    TempRoot(std::env::temp_dir().join(format!("dendra 시험 {name} {}-{n}", std::process::id())))
}

struct Dndr {
    exe: PathBuf,
    data: PathBuf,
    appdata: PathBuf,
}

impl Dndr {
    fn run(&self, args: &[&str], browser: &str) -> Output {
        Command::new(&self.exe)
            .arg("--data-dir")
            .arg(&self.data)
            .args(args)
            .env("DENDRA_BROWSER", browser)
            .env("APPDATA", &self.appdata)
            .env(
                dendra_core::adapter::claude::ENV_EXE,
                self.appdata.join("claude"),
            )
            .output()
            .expect("dndr 실행")
    }

    fn ok(&self, args: &[&str]) -> String {
        let o = self.run(args, "none");
        assert!(
            o.status.success(),
            "dndr {args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8(o.stdout).unwrap()
    }
}

struct Stopper<'a>(&'a Dndr);

impl Drop for Stopper<'_> {
    fn drop(&mut self) {
        let _ = self.0.run(&["--no-start", "daemon", "stop"], "none");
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

    fn json(&self) -> Value {
        assert_eq!(self.status, 200, "{}", self.body);
        serde_json::from_str(&self.body).unwrap()
    }
}

fn http(port: u16, method: &str, path: &str, host: &str, extra: &[&str]) -> Got {
    http_body(port, method, path, host, extra, None)
}

fn http_body(
    port: u16,
    method: &str,
    path: &str,
    host: &str,
    extra: &[&str],
    body: Option<&str>,
) -> Got {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let mut t = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\n");
    for e in extra {
        t.push_str(e);
        t.push_str("\r\n");
    }
    match body {
        Some(b) => t.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{b}",
            b.len()
        )),
        None if method != "GET" => t.push_str("Content-Length: 0\r\n\r\n"),
        None => t.push_str("\r\n"),
    }
    s.write_all(t.as_bytes()).unwrap();
    let mut buf = Vec::new();
    if let Err(e) = s.read_to_end(&mut buf) {
        assert!(!buf.is_empty(), "응답 없이 끊겼다: {e}");
    }
    let all = String::from_utf8(buf).unwrap();
    let (head, body) = all.split_once("\r\n\r\n").unwrap();
    Got {
        status: head.split(' ').nth(1).unwrap().parse().unwrap(),
        head: head.to_string(),
        body: body.to_string(),
    }
}

fn split_url(url: &str) -> (u16, String) {
    let rest = url.trim().strip_prefix("http://127.0.0.1:").expect(url);
    let (port, query) = rest.split_once("/?t=").expect(url);
    (port.parse().unwrap(), query.to_string())
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to.join(e.file_name()));
        } else {
            std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
    }
}

#[test]
fn 인자_없는_dndr이_데몬을_띄우고_웹_화면의_문을_지킨다() {
    let root = temp_root("웹 화면");
    let exe = root.0.join(dendra_core::paths::native(
        r"실행 파일 폴더\dndr 사본\dndr.exe",
    ));
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_dndr"), &exe).unwrap();
    let appdata = root
        .0
        .join(dendra_core::paths::native(r"빈 AppData\Roaming"));
    std::fs::create_dir_all(&appdata).unwrap();
    let d = Dndr {
        exe,
        data: root
            .0
            .join(dendra_core::paths::native(r"데이터 폴더\회사 가 나")),
        appdata,
    };
    let _stop = Stopper(&d);

    let o = d.run(&[], "크롬");
    assert_eq!(
        o.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(!d.data.exists());

    let o = d.run(&[], "none");
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "{err}");
    assert!(err.contains("데몬을 띄웠습니다"), "{err}");
    let url = String::from_utf8(o.stdout).unwrap();
    let (port, token) = split_url(&url);
    assert_eq!(token.len(), 64, "{url}");
    let host = format!("127.0.0.1:{port}");

    assert_eq!(http(port, "GET", "/", &host, &[]).status, 401);
    assert_eq!(http(port, "GET", "/api/nodes", &host, &[]).status, 401);
    assert_eq!(
        http(port, "GET", &format!("/?t={token}"), "evil.example", &[]).status,
        403
    );
    assert_eq!(
        http(
            port,
            "GET",
            &format!("/?t={token}"),
            &host,
            &["Origin: http://evil.example"]
        )
        .status,
        403
    );

    let g = http(
        port,
        "GET",
        &format!("/?t={token}"),
        &host,
        &["Sec-Fetch-Site: none"],
    );
    assert_eq!(g.status, 200, "{}", g.body);
    let set = g.header("Set-Cookie").unwrap();
    assert!(
        set.contains("HttpOnly") && set.contains("SameSite=Strict"),
        "{set}"
    );
    let cookie = format!("Cookie: {}", set.split(';').next().unwrap());
    let key = g
        .body
        .split(r#"<meta name="dndr-key" content=""#)
        .nth(1)
        .and_then(|r| r.split('"').next())
        .filter(|k| k.len() == 64)
        .unwrap_or_else(|| panic!("창 열쇠가 없다: {}", g.body))
        .to_string();
    assert!(!set.contains(&key));
    let key = format!("X-Dendra-Key: {key}");
    let origin = format!("Origin: http://127.0.0.1:{port}");
    let api = [cookie.as_str(), key.as_str()];
    let write = [cookie.as_str(), key.as_str(), origin.as_str()];
    assert_eq!(
        http(port, "GET", &format!("/?t={token}"), &host, &[]).status,
        403
    );

    assert_eq!(
        http(port, "GET", "/api/nodes", "evil.example", &api).status,
        403
    );
    assert_eq!(
        http(
            port,
            "GET",
            "/api/events",
            &host,
            &[&cookie, &key, "Origin: http://evil.example"]
        )
        .status,
        403
    );
    assert_eq!(
        http_body(port, "POST", "/api/card/new", &host, &api, Some("{}")).status,
        403
    );
    assert_eq!(
        http(port, "GET", "/api/nodes", &host, &[&cookie]).status,
        401
    );
    assert_eq!(
        http_body(
            port,
            "POST",
            "/api/card/new",
            &host,
            &[&cookie, &origin],
            Some(r#"{"title":"몰래"}"#)
        )
        .status,
        401
    );

    let g = http(port, "GET", "/", &host, &[&cookie]);
    assert_eq!(g.status, 200);
    assert!(g.body.contains(r#"id="tree-sec""#), "{}", g.body);
    let v = http(port, "GET", "/api/knowledge", &host, &api).json();
    assert!(v["path"].is_null(), "{v}");
    d.ok(&["node", "add", "--kind", "company", "--title", "한글 회사"]);
    let v = http(port, "GET", "/api/nodes", &host, &api).json();
    assert_eq!(v["nodes"][0]["title"], "한글 회사", "{v}");
    let v = http(port, "GET", "/api/running", &host, &api).json();
    assert_eq!(v["node_ids"], serde_json::json!([]));

    let repo = root
        .0
        .join(dendra_core::paths::native(r"회사 자료\지식 저장소"));
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("template")
            .join("ko"),
        &repo,
    );
    git(&repo, &["init", "-q"]);
    git(&repo, &["config", "user.name", "시험 사용자"]);
    git(&repo, &["config", "user.email", "test@example.invalid"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "뼈대"]);
    d.ok(&["connect", repo.to_str().unwrap()]);
    d.ok(&[
        "card",
        "new",
        "--title",
        "웹 화면에서 볼 카드",
        "--condition",
        "한글이 보인다",
    ]);
    let v = http(port, "GET", "/api/knowledge", &host, &api).json();
    assert!(
        v["path"]
            .as_str()
            .unwrap()
            .ends_with(&dendra_core::paths::native(r"회사 자료\지식 저장소")),
        "{v}"
    );
    let v = http(port, "GET", "/api/cards", &host, &api).json();
    let card = v["cards"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["title"] == "웹 화면에서 볼 카드")
        .unwrap_or_else(|| panic!("{v}"));
    assert_eq!(card["state"], "대기");
    let n = card["number"].as_u64().unwrap();
    let v = http(port, "GET", &format!("/api/card?n={n}"), &host, &api).json();
    assert_eq!(v["card"]["conditions"][0]["text"], "한글이 보인다");

    let post = |path: &str, body: &str| {
        let g = http_body(port, "POST", path, &host, &write, Some(body));
        assert_eq!(g.status, 200, "{path}: {}", g.body);
        let v: Value = serde_json::from_str(&g.body).unwrap();
        assert_ne!(v["type"], "error", "{path}: {v}");
        v
    };
    let v = post(
        "/api/card/new",
        r#"{"title":"화면에서 만든 카드 \"따옴표\"","conditions":["보고서가 있다","  "],"service":""}"#,
    );
    let made = &v["change"]["cards"][0];
    assert_eq!(made["title"], "화면에서 만든 카드 \"따옴표\"", "{v}");
    let g = http_body(
        port,
        "POST",
        "/api/card/new",
        &host,
        &write,
        Some(&format!(
            r#"{{"title":"{}","conditions":["x"],"service":""}}"#,
            "가".repeat(201)
        )),
    );
    assert_eq!(g.status, 400, "{}", g.body);
    assert!(g.body.contains("200자까지"), "{}", g.body);
    assert_eq!(made["conditions"].as_array().unwrap().len(), 1);
    let m = made["number"].as_u64().unwrap();
    let file = repo.join(dendra_core::paths::native(
        &made["file"].as_str().unwrap().replace('/', r"\"),
    ));
    assert!(file.is_file(), "{}", file.display());
    let v = post("/api/card/session", &format!(r#"{{"number":{m}}}"#));
    let node_id = v["node"]["id"].as_i64().unwrap();
    assert!(v["node"]["native_session_id"].is_string(), "{v}");
    post(
        "/api/card/move",
        &format!(r#"{{"number":{m},"to":"진행"}}"#),
    );
    let g = http_body(
        port,
        "POST",
        "/api/card/move",
        &host,
        &write,
        Some(&format!(r#"{{"number":{m},"to":"검토","by":""}}"#)),
    );
    assert_eq!(g.status, 200, "{}", g.body);
    let v: Value = serde_json::from_str(&g.body).unwrap();
    assert_eq!(v["type"], "error", "{v}");
    assert!(
        v["message"]
            .as_str()
            .unwrap()
            .contains("체크되지 않아 검토로 옮길 수 없습니다"),
        "{v}"
    );
    let v = http(port, "GET", &format!("/api/card?n={m}"), &host, &api).json();
    assert_eq!(v["card"]["state"], "진행", "{v}");
    let refused = |body: String, want: &str| {
        let g = http_body(port, "POST", "/api/card/check", &host, &write, Some(&body));
        let v: Value = serde_json::from_str(&g.body).unwrap();
        assert_eq!(v["type"], "error", "{v}");
        assert!(v["message"].as_str().unwrap().contains(want), "{v}");
    };
    refused(
        format!(r#"{{"number":{m},"index":1,"text":"옛 조건"}}"#),
        "화면에서 본 것과 다릅니다",
    );
    refused(
        format!(r#"{{"number":{m},"index":1,"text":"보고서가 있다","by":"노드 {node_id}"}}"#),
        "작업한 쪽이라 확인한 사람으로 체크할 수 없습니다",
    );
    let v = http(port, "GET", &format!("/api/card?n={m}"), &host, &api).json();
    assert_eq!(v["card"]["conditions"][0]["checked"], false, "{v}");
    let g = http_body(
        port,
        "POST",
        "/api/card/check",
        &host,
        &write,
        Some(&format!(r#"{{"number":{m},"index":1}}"#)),
    );
    assert_ne!(g.status, 200, "{}", g.body);
    post(
        "/api/card/check",
        &format!(r#"{{"number":{m},"index":1,"text":"보고서가 있다","by":"김 확인"}}"#),
    );
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("완료 조건 1 체크: 보고서가 있다. 확인: 김 확인"),
        "{text}"
    );
    post(
        "/api/card/move",
        &format!(r#"{{"number":{m},"to":"검토","by":""}}"#),
    );
    let g = http_body(
        port,
        "POST",
        "/api/card/move",
        &host,
        &write,
        Some(&format!(
            r#"{{"number":{m},"to":"완료","by":"노드 {node_id}"}}"#
        )),
    );
    let v: Value = serde_json::from_str(&g.body).unwrap();
    assert_eq!(v["type"], "error", "{v}");
    post(
        "/api/card/move",
        &format!(r#"{{"number":{m},"to":"완료","by":"김 확인"}}"#),
    );
    let shown = d.ok(&["card", "show", &m.to_string()]);
    assert!(shown.contains("완료"), "{shown}");
    let log = String::from_utf8(
        Command::new("git")
            .args(["log", "--format=%s"])
            .current_dir(&repo)
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    assert!(
        log.lines().count() >= 6,
        "카드마다 커밋이 남아야 한다: {log}"
    );

    let n2 = d.ok(&["card", "new", "--title", "보낼 카드", "--condition", "x"]);
    let n2: u64 = n2
        .split_whitespace()
        .find_map(|w| w.trim_matches(|c: char| !c.is_ascii_digit()).parse().ok())
        .unwrap_or_else(|| panic!("{n2}"));
    let v = post("/api/card/session", &format!(r#"{{"number":{n2}}}"#));
    let node2 = v["node"]["id"].as_i64().unwrap();
    let g = http_body(
        port,
        "POST",
        "/api/session/send",
        &host,
        &write,
        Some(&format!(
            r#"{{"node_id":{node2},"message":"한글로 보낸 일\n둘째 줄"}}"#
        )),
    );
    assert_eq!(g.status, 200, "{}", g.body);
    assert!(
        g.header("Content-Type")
            .unwrap()
            .starts_with("text/event-stream")
    );
    let end = g
        .body
        .split("event: end\ndata: ")
        .nth(1)
        .and_then(|r| r.lines().next())
        .unwrap_or_else(|| panic!("{}", g.body));
    let end: Value = serde_json::from_str(end).unwrap();
    assert_eq!(end["type"], "error", "{end}");
    let v = http(
        port,
        "GET",
        &format!("/api/ledger?node={node2}"),
        &host,
        &api,
    )
    .json();
    let entry = &v["entries"][0];
    assert_eq!(entry["outcome"], "not_started", "{v}");
    let id = entry["id"].as_i64().unwrap();
    let v = http(
        port,
        "GET",
        &format!("/api/ledger/entry?id={id}"),
        &host,
        &api,
    )
    .json();
    assert_eq!(v["entry"]["request"], "한글로 보낸 일\n둘째 줄");
    let cli = d.ok(&["log", "show", &id.to_string()]);
    assert!(cli.contains("한글로 보낸 일"), "{cli}");

    let o = d.run(&[], "none");
    assert!(o.status.success());
    assert!(!String::from_utf8_lossy(&o.stderr).contains("데몬을 띄웠습니다"));
    let (port2, token2) = split_url(&String::from_utf8(o.stdout).unwrap());
    assert_eq!(port2, port);
    assert_ne!(token2, token);

    let log = std::fs::read_to_string(d.data.join("daemon.log")).unwrap();
    assert!(log.contains(&format!("http://127.0.0.1:{port}/")), "{log}");
    assert!(!log.contains(&token), "데몬 기록에 토큰이 남으면 안 된다");

    let o = d.run(&["daemon", "stop"], "none");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
}
