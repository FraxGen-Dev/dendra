#[path = "../../dendra-core/src/scratch.rs"]
mod scratch;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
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
    lang: Option<&'static str>,
}

impl Dndr {
    fn new(root: &TempRoot, lang: Option<&'static str>) -> Dndr {
        let exe = root.0.join(dendra_core::paths::native(
            r"실행 파일 폴더\dndr 사본\dndr.exe",
        ));
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::copy(env!("CARGO_BIN_EXE_dndr"), &exe).unwrap();
        let appdata = root
            .0
            .join(dendra_core::paths::native(r"빈 AppData\Roaming"));
        std::fs::create_dir_all(&appdata).unwrap();
        Dndr {
            exe,
            data: root
                .0
                .join(dendra_core::paths::native(r"데이터 폴더\회사 가 나")),
            appdata,
            lang,
        }
    }

    fn run(&self, args: &[&str]) -> Output {
        let mut c = Command::new(&self.exe);
        c.arg("--data-dir")
            .arg(&self.data)
            .args(args)
            .env("DENDRA_BROWSER", "none")
            .env("APPDATA", &self.appdata)
            .env(
                dendra_core::adapter::claude::ENV_EXE,
                self.appdata.join("claude"),
            );
        match self.lang {
            Some(l) => c.env(dendra_core::lang::ENV, l),
            None => c.env_remove(dendra_core::lang::ENV),
        };
        c.output().expect("dndr 실행")
    }
}

struct Stopper<'a>(&'a Dndr);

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

struct Window {
    port: u16,
    cookie: String,
    key: String,
    origin: String,
    first: Got,
}

impl Window {
    fn api(&self) -> [&str; 2] {
        [&self.cookie, &self.key]
    }

    fn write(&self) -> [&str; 3] {
        [&self.cookie, &self.key, &self.origin]
    }
}

fn open(d: &Dndr) -> Window {
    let o = d.run(&[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let url = String::from_utf8(o.stdout).unwrap();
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
    let set = g.header("Set-Cookie").unwrap();
    let cookie = format!("Cookie: {}", set.split(';').next().unwrap());
    let key = g
        .body
        .split(r#"<meta name="dndr-key" content=""#)
        .nth(1)
        .and_then(|r| r.split('"').next())
        .filter(|k| k.len() == 64)
        .unwrap_or_else(|| panic!("창 열쇠가 없다: {}", g.body))
        .to_string();
    Window {
        port,
        cookie,
        key: format!("X-Dendra-Key: {key}"),
        origin: format!("Origin: http://127.0.0.1:{port}"),
        first: g,
    }
}

fn hangul(s: &str) -> bool {
    s.chars().any(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c))
}

#[test]
fn 영어_화면_말의_데몬은_영어_화면과_말_표를_준다() {
    let root = temp_root("웹 영어");
    let d = Dndr::new(&root, Some("en"));
    let _stop = Stopper(&d);
    let w = open(&d);

    let html = &w.first.body;
    assert!(html.contains(r#"<html lang="en">"#), "{html}");
    assert!(!html.contains("{{") && !html.contains("}}"), "{html}");
    assert!(!hangul(html), "{html}");
    assert!(html.contains(">Readiness check</h2>"), "{html}");
    assert!(html.contains(r#"<script src="/lang.js" defer></script>"#));
    let g = http(w.port, "GET", "/", &[&w.cookie], None);
    assert_eq!(g.status, 200, "{}", g.body);
    assert!(g.body.contains(r#"<html lang="en">"#) && !hangul(&g.body));

    let g = http(w.port, "GET", "/lang.js", &[&w.cookie], None);
    assert_eq!(g.status, 200, "{}", g.body);
    assert!(
        g.header("Content-Type")
            .unwrap()
            .starts_with("text/javascript")
    );
    assert_eq!(g.header("Cache-Control").as_deref(), Some("no-store"));
    assert!(
        g.body.contains(r#"window.DENDRA_LANG = "en";"#),
        "{}",
        g.body
    );
    assert!(
        g.body.contains(r#""준비 점검": "Readiness check""#),
        "{}",
        g.body
    );
    assert!(g.body.contains("function t(s, v)"), "{}", g.body);
    assert_eq!(http(w.port, "GET", "/lang.js", &[], None).status, 401);

    let g = http(w.port, "GET", "/api/card?n=x", &w.api(), None);
    assert_eq!(g.status, 400);
    assert_eq!(g.body.trim(), "The card number (n) must be a number.");

    let v = http(w.port, "GET", "/api/lang", &w.api(), None).json();
    assert_eq!(v["lang"], "en", "{v}");
    assert_eq!(v["source"], "env", "{v}");
    assert_eq!(v["choices"][1]["name"], "한국어", "{v}");

    let setting = d.data.join(dendra_core::lang::SETTING_FILE);
    let body = Some(r#"{"lang":"ko"}"#);
    for extra in [
        vec![w.cookie.as_str(), w.origin.as_str()],
        vec![w.cookie.as_str(), w.key.as_str()],
        vec![w.key.as_str(), w.origin.as_str()],
        vec![],
    ] {
        let g = http(w.port, "POST", "/api/lang", &extra, body);
        assert!(matches!(g.status, 401 | 403), "{extra:?}: {}", g.status);
        assert!(!setting.exists(), "{extra:?}");
    }
    let g = http(
        w.port,
        "POST",
        "/api/lang",
        &w.write(),
        Some(r#"{"lang":"fr"}"#),
    );
    assert_eq!(g.status, 400, "{}", g.body);
    let g = http(
        w.port,
        "POST",
        "/api/lang",
        &w.write(),
        Some(r#"{"lang":"ko","x":1}"#),
    );
    assert_eq!(g.status, 400, "{}", g.body);
    assert!(!setting.exists());
    let v = http(w.port, "POST", "/api/lang", &w.write(), body).json();
    assert_eq!(v["lang"], "en", "{v}");
    assert_eq!(v["saved"], "ko", "{v}");
    assert_eq!(std::fs::read_to_string(&setting).unwrap().trim(), "ko");
}

#[test]
fn 화면에서_고른_말을_저장하면_화면이_그_말로_바뀐다() {
    let root = temp_root("웹 말 고르기");
    let d = Dndr::new(&root, None);
    let _stop = Stopper(&d);
    let w = open(&d);
    let setting = d.data.join(dendra_core::lang::SETTING_FILE);

    for (code, other) in [("en", "ko"), ("ko", "en"), ("en", "ko")] {
        let v = http(
            w.port,
            "POST",
            "/api/lang",
            &w.write(),
            Some(&format!(r#"{{"lang":"{code}"}}"#)),
        )
        .json();
        assert_eq!(v["lang"], code, "{v}");
        assert_eq!(v["source"], "setting", "{v}");
        assert_eq!(std::fs::read_to_string(&setting).unwrap().trim(), code);
        let page = http(w.port, "GET", "/", &[&w.cookie], None);
        assert!(
            page.body.contains(&format!(r#"<html lang="{code}">"#)),
            "{}",
            page.body
        );
        assert!(!page.body.contains(&format!(r#"<html lang="{other}">"#)));
        assert!(!page.body.contains("{{"));
        let js = http(w.port, "GET", "/lang.js", &[&w.cookie], None).body;
        assert!(
            js.contains(&format!(r#"window.DENDRA_LANG = "{code}";"#)),
            "{js}"
        );
        if code == "ko" {
            assert!(page.body.contains(">준비 점검</h2>"), "{}", page.body);
            assert!(js.contains("window.DENDRA_T = {};"), "{js}");
        } else {
            assert!(page.body.contains(">Readiness check</h2>"), "{}", page.body);
            assert!(!hangul(&page.body));
        }
        assert_eq!(
            dendra_core::lang::saved(&d.data).map(|l| l.code()),
            Some(code)
        );
    }
}
