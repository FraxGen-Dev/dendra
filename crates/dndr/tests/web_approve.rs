#[path = "../../dendra-core/src/scratch.rs"]
mod scratch;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

struct TempRoot(PathBuf);

impl Drop for TempRoot {
    fn drop(&mut self) {
        crate::scratch::clean(&self.0);
    }
}

struct Env {
    data: PathBuf,
    home: PathBuf,
    appdata: PathBuf,
}

impl Env {
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_dndr"))
            .arg("--data-dir")
            .arg(&self.data)
            .args(args)
            .env("DENDRA_BROWSER", "none")
            .env("DENDRA_USER_HOME", &self.home)
            .env("APPDATA", &self.appdata)
            .env(
                dendra_core::adapter::claude::ENV_EXE,
                self.appdata.join("claude"),
            )
            .output()
            .expect("dndr 실행")
    }

    fn ok(&self, args: &[&str]) -> String {
        let o = self.run(args);
        assert!(
            o.status.success(),
            "dndr {args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8(o.stdout).unwrap()
    }
}

struct Stopper<'a>(&'a Env);

impl Drop for Stopper<'_> {
    fn drop(&mut self) {
        let _ = self.0.run(&["--no-start", "daemon", "stop"]);
    }
}

struct Got {
    status: u16,
    head: String,
    body: String,
}

impl Got {
    fn json(&self) -> Value {
        assert_eq!(self.status, 200, "{}", self.body);
        serde_json::from_str(&self.body).unwrap()
    }
}

fn http(port: u16, method: &str, path: &str, extra: &[&str], body: Option<&str>) -> Got {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let mut t = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n");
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

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push(p);
        }
    }
    out
}

const CRED: &str = "CRED-MARKER-웹승인-1234567890abcdef";

#[test]
fn 웹_화면에서_개인_설정을_옮기고_직접_친_수락으로_승인한다() {
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = TempRoot(
        std::env::temp_dir().join(format!("dendra 시험 웹 승인 {}-{n}", std::process::id())),
    );
    let native = dendra_core::paths::native;
    let e = Env {
        data: root.0.join(native(r"데이터 폴더\Dendra 자료")),
        home: root.0.join(native(r"홈 폴더\김 직원")),
        appdata: root.0.join(native(r"빈 AppData\Roaming")),
    };
    std::fs::create_dir_all(&e.appdata).unwrap();
    let c = e.home.join(".claude");
    std::fs::create_dir_all(&c).unwrap();
    std::fs::write(c.join("CLAUDE.md"), "# 말투\n- 짧게 쓴다.\n").unwrap();
    std::fs::write(c.join(".credentials.json"), format!("{{\"t\":\"{CRED}\"}}")).unwrap();
    std::fs::write(
        e.home.join(".claude.json"),
        r#"{"mcpServers": {"사내 위키": {"command": "wiki.exe", "env": {"API_TOKEN": "secret-value-web-039"}}}}"#,
    )
    .unwrap();
    let _stop = Stopper(&e);

    let repo = root.0.join(native(r"회사 자료\지식 저장소"));
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("template")
            .join("ko"),
        &repo,
    );
    git(&repo, &["init", "-q"]);
    git(&repo, &["config", "user.name", "김 민지"]);
    git(&repo, &["config", "user.email", "minji@example.invalid"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "뼈대"]);
    e.ok(&["connect", repo.to_str().unwrap()]);

    let url = e.ok(&[]);
    let rest = url.trim().strip_prefix("http://127.0.0.1:").expect(&url);
    let (port, token) = rest.split_once("/?t=").expect(&url);
    let port: u16 = port.parse().unwrap();
    let g = http(
        port,
        "GET",
        &format!("/?t={token}"),
        &["Sec-Fetch-Site: none"],
        None,
    );
    assert_eq!(g.status, 200, "{}", g.body);
    let cookie = g
        .head
        .lines()
        .find_map(|l| l.strip_prefix("Set-Cookie: "))
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let key = g
        .body
        .split(r#"<meta name="dndr-key" content=""#)
        .nth(1)
        .and_then(|r| r.split('"').next())
        .unwrap()
        .to_string();
    let cookie = format!("Cookie: {cookie}");
    let key = format!("X-Dendra-Key: {key}");
    let origin = format!("Origin: http://127.0.0.1:{port}");
    let api = [cookie.as_str(), key.as_str()];
    let write = [cookie.as_str(), key.as_str(), origin.as_str()];
    let mut seen = String::new();
    let mut get = |path: &str| {
        let g = http(port, "GET", path, &api, None);
        seen.push_str(&g.body);
        g.json()
    };

    let v = get("/api/personal")["view"].clone();
    let find = |v: &Value, place: &str, id: &str| {
        v["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["where"] == place && r["id"] == id)
            .unwrap_or_else(|| panic!("{id}: {v}"))
            .clone()
    };
    let rule = find(&v, "global", "claude:rule:CLAUDE.md#말투")["key"]
        .as_str()
        .unwrap()
        .to_string();
    let mcp = find(&v, "global", "claude:mcp:사내 위키")["key"]
        .as_str()
        .unwrap()
        .to_string();
    let item = get(&format!("/api/personal/item?key={mcp}"));
    let text = item["view"]["detail"]["text"].as_str().unwrap();
    assert!(
        text.contains("API_TOKEN") && text.contains("••••") && !text.contains("secret-value"),
        "{text}"
    );
    assert!(!v["notes"].to_string().contains("(카드 0"), "{v}");

    let body = json!({ "keys": [rule, mcp] }).to_string();
    let g = http(port, "POST", "/api/personal/copy", &write, Some(&body));
    let v = g.json();
    let done = v["view"]["done"].to_string();
    assert!(done.contains("옮김 규칙 말투"), "{done}");
    assert!(done.contains("승인 기다림에서 수락할 때까지"), "{done}");
    assert!(!done.contains("dndr personal approve"), "{done}");

    let a = get("/api/approvals");
    assert_eq!(a["by"], "김 민지", "{a}");
    assert!(a["hr"].is_null(), "{a}");
    let p = a["personal"].as_array().unwrap();
    assert_eq!(p.len(), 1, "{a}");
    let (no, pkey) = (
        p[0]["no"].as_u64().unwrap(),
        p[0]["key"].as_str().unwrap().to_string(),
    );
    let pick = json!([{ "no": no, "key": pkey }]);

    for b in [
        json!({ "approve": true, "items": pick }),
        json!({ "approve": true, "items": pick, "confirm": "수 락" }),
        json!({ "approve": true, "items": pick, "confirm": "수락", "by": "대표" }),
    ] {
        let g = http(
            port,
            "POST",
            "/api/personal/decide",
            &write,
            Some(&b.to_string()),
        );
        assert_eq!(g.status, 400, "{b}: {}", g.body);
    }
    let g = http(
        port,
        "POST",
        "/api/hr/decide",
        &write,
        Some(
            &json!({ "approve": true, "items": [{ "no": 1, "fp": "0" }], "confirm": "수락" })
                .to_string(),
        ),
    );
    assert_eq!(g.status, 409, "{}", g.body);
    let o = e.ok(&["personal", "--json"]);
    let pj: Value = serde_json::from_str(&o).unwrap();
    assert_eq!(
        find(&pj, "dendra", "claude:mcp:사내 위키")["status"],
        "pending"
    );

    let b = json!({ "approve": true, "items": pick, "confirm": "수락" });
    let v = http(
        port,
        "POST",
        "/api/personal/decide",
        &write,
        Some(&b.to_string()),
    )
    .json();
    assert!(v["view"]["done"].to_string().contains("김 민지"), "{v}");
    let pj: Value = serde_json::from_str(&e.ok(&["personal", "--json"])).unwrap();
    assert_eq!(
        find(&pj, "dendra", "claude:mcp:사내 위키")["status"],
        "active"
    );
    assert!(
        get("/api/approvals")["personal"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    let d_rule = find(&pj, "dendra", "claude:rule:CLAUDE.md#말투")["key"]
        .as_str()
        .unwrap()
        .to_string();
    let body = json!({ "keys": [d_rule] }).to_string();
    let v = http(port, "POST", "/api/personal/off", &write, Some(&body)).json();
    assert!(v["view"]["done"].to_string().contains("뺌"), "{v}");
    let v = http(port, "POST", "/api/personal/on", &write, Some(&body)).json();
    assert!(v["view"]["done"].to_string().contains("되살림"), "{v}");

    let mut all = seen;
    for f in walk(&e.data) {
        all.push_str(&String::from_utf8_lossy(
            &std::fs::read(f).unwrap_or_default(),
        ));
    }
    assert!(!all.contains(CRED));
    assert!(!all.contains("secret-value-web-039"));
    assert_eq!(
        std::fs::read_to_string(c.join("CLAUDE.md")).unwrap(),
        "# 말투\n- 짧게 쓴다.\n"
    );
    assert!(
        std::fs::read_to_string(e.data.join("personal").join("state.json"))
            .unwrap()
            .contains("김 민지")
    );
}
