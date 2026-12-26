use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dendra_core::proto::{Request, Response};
use dendra_core::store::ServiceRepo;

use super::{Server, Source};
use crate::install::{self, Control, Launch, Outcome, Plan, Window};
use crate::ready::{self, Item, State};
use crate::session::Progress;

pub(super) struct NoLaunch;

impl Launch for NoLaunch {
    fn launch(&self, plan: &Plan, _: &Control) -> Outcome {
        panic!("이 시험은 아무것도 띄우지 않는다: {plan:?}");
    }
}

#[derive(Default)]
struct FakeLaunch {
    plans: Mutex<Vec<Plan>>,
    release: AtomicBool,
}

impl Launch for FakeLaunch {
    fn launch(&self, plan: &Plan, ctl: &Control) -> Outcome {
        self.plans.lock().unwrap().push(plan.clone());
        let end = Instant::now() + Duration::from_secs(10);
        match plan.window {
            Window::Hidden => {
                while !self.release.load(Ordering::SeqCst) && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Outcome::Exit(0)
            }
            Window::Quiet => {
                while !ctl.stop.load(Ordering::SeqCst) && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Outcome::Stopped
            }
            Window::Console => Outcome::LoggedIn,
        }
    }
}

struct Fake {
    repo: PathBuf,
    services: Vec<ServiceRepo>,
    calls: Mutex<Vec<Request>>,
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
            Request::ServiceList => Response::Services {
                services: self.services.clone(),
                notices: vec![],
            },
            other => panic!("준비 점검이 보내면 안 되는 요청: {other:?}"),
        }
    }

    fn send(
        &self,
        _: i64,
        _: &str,
        _: &dyn Fn(Progress),
        _: &(dyn Fn() -> bool + Sync),
    ) -> Response {
        panic!("준비 점검은 모델을 부르지 않는다");
    }
}

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        crate::scratch::clean(&self.0);
    }
}

fn temp(tag: &str) -> Temp {
    let dir = std::env::temp_dir().join(format!(
        "dendra 시험 준비 점검 {} {tag}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Temp(dir)
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn nameless_repo(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-q"]);
    git(dir, &["config", "--local", "user.name", ""]);
    assert!(
        !std::process::Command::new("git")
            .args(["var", "GIT_AUTHOR_IDENT"])
            .current_dir(dir)
            .output()
            .unwrap()
            .status
            .success(),
        "이름을 모르는 저장소여야 한다"
    );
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

struct Win {
    cookie: String,
    key: String,
    origin: String,
}

impl Win {
    fn post(&self, port: u16, path: &str, body: &str) -> serde_json::Value {
        let g = send(
            port,
            "POST",
            path,
            &[
                &self.cookie,
                &self.key,
                &self.origin,
                "Content-Type: application/json",
                "Sec-Fetch-Site: same-origin",
            ],
            Some(body),
        );
        assert_eq!(g.status, 200, "{path} {body}: {}", g.body);
        serde_json::from_str(&g.body).unwrap()
    }

    fn setup(&self, port: u16) -> serde_json::Value {
        let g = send(port, "GET", "/api/setup", &[&self.cookie, &self.key], None);
        assert_eq!(g.status, 200, "{}", g.body);
        serde_json::from_str(&g.body).unwrap()
    }

    fn settled(&self, port: u16) -> serde_json::Value {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let v = self.setup(port);
            let job_running = v["job"]["state"] == "running";
            if v["checking"] == false && !job_running {
                return v;
            }
            assert!(Instant::now() < end, "끝나지 않는다: {v}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn window(server: &Server) -> Win {
    let (cookie, key) = server.test_window();
    Win {
        cookie,
        key,
        origin: format!("Origin: http://127.0.0.1:{}", server.port),
    }
}

fn state<'a>(v: &'a serde_json::Value, id: &str) -> &'a serde_json::Value {
    v["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == id)
        .unwrap_or_else(|| panic!("{id} 없음: {v}"))
}

struct Tools(Vec<PathBuf>);
impl install::Find for Tools {
    fn installer(&self, name: &str) -> Option<PathBuf> {
        self.0
            .iter()
            .map(|d| d.join(format!("{name}.exe")))
            .find(|p| p.is_file())
    }
}

fn row(id: &'static str, st: State) -> Item {
    Item {
        id,
        name: id,
        required: id == "claude",
        state: st,
        version: None,
        detail: "설명".into(),
        url: "https://example.invalid/",
        service: None,
        install: None,
        login: None,
        can_set: false,
    }
}

#[test]
fn 설치와_로그인은_같은_문을_지나_정해진_명령_하나만_띄우고_다시_점검한다() {
    let t = temp("설치");
    let tools = t.0.join(r"도구 폴더\bin");
    std::fs::create_dir_all(&tools).unwrap();
    std::fs::write(tools.join("winget.exe"), b"").unwrap();
    let claude_exe = t.0.join(r"박 대표\.local\bin\claude.exe");
    let runs = Arc::new(AtomicUsize::new(0));
    let (r2, tools2, claude2) = (Arc::clone(&runs), tools.clone(), claude_exe.clone());
    let checker: super::Checker = Arc::new(move |_| {
        let n = r2.fetch_add(1, Ordering::SeqCst);
        let f = Tools(vec![tools2.clone()]);
        let mut gh = row("gh", State::Missing);
        gh.install = install::install_plan("gh", &f);
        let mut claude = row("claude", State::Login);
        claude.login = install::login_plan("claude", &claude2);
        if n > 0 {
            gh = row("gh", State::Ok);
        }
        vec![gh, claude]
    });
    let fake = Arc::new(Fake {
        repo: t.0.join("지식 저장소"),
        services: vec![],
        calls: Mutex::default(),
    });
    let launch = Arc::new(FakeLaunch::default());
    let server = Server::start_inner(
        Arc::clone(&fake) as Arc<dyn Source>,
        None,
        super::REQUEST_DEADLINE,
        checker,
        Arc::clone(&launch) as Arc<dyn Launch>,
    )
    .unwrap();
    let port = server.port;
    let w = window(&server);
    let body = r#"{"tool":"gh","action":"install"}"#;

    let path = super::setup::RUN_PATH;
    assert_eq!(path, "/api/setup/run");
    let json = "Content-Type: application/json";
    let cases: Vec<(Vec<&str>, u16)> = vec![
        (vec![&w.cookie, &w.origin, json], 401),
        (vec![&w.cookie, &w.key, json], 403),
        (
            vec![&w.cookie, &w.key, "Origin: http://evil.example", json],
            403,
        ),
        (
            vec![
                &w.cookie,
                &w.key,
                &w.origin,
                json,
                "Sec-Fetch-Site: cross-site",
            ],
            403,
        ),
        (
            vec![&w.cookie, &w.key, &w.origin, "Content-Type: text/plain"],
            415,
        ),
    ];
    for (h, want) in cases {
        assert_eq!(
            send(port, "POST", path, &h, Some(body)).status,
            want,
            "{h:?}"
        );
    }
    assert_eq!(
        send(port, "GET", path, &[&w.cookie, &w.key], None).status,
        404
    );
    for bad in [
        r#"{"tool":"gh","action":"install","command":"calc.exe"}"#,
        r#"{"tool":"gh","action":"install","url":"https://evil.example/x.ps1"}"#,
        r#"{"tool":"gh","action":"exec"}"#,
        r#"{"tool":"gh"}"#,
        r#""gh""#,
    ] {
        let g = send(
            port,
            "POST",
            path,
            &[&w.cookie, &w.key, &w.origin, json],
            Some(bad),
        );
        assert_eq!(g.status, 400, "{bad}: {}", g.body);
    }
    let v = w.post(port, path, body);
    assert_eq!(v["type"], "error", "{v}");
    assert!(launch.plans.lock().unwrap().is_empty());

    let v = w.settled(port);
    let gh = state(&v, "gh");
    assert_eq!(gh["state"], "missing");
    assert!(
        gh["install"]["lines"][0]
            .as_str()
            .unwrap()
            .starts_with("받는 곳")
    );
    assert_eq!(gh["install"]["admin"], true);
    assert!(
        gh["install"]["shown"]
            .as_str()
            .unwrap()
            .starts_with("winget install --id GitHub.cli")
    );
    assert!(gh["install"].get("program").is_none() && gh["install"].get("args").is_none());

    for bad in [
        r#"{"tool":"gh","action":"login"}"#,
        r#"{"tool":"cmd","action":"install"}"#,
        r#"{"tool":"claude","action":"install"}"#,
    ] {
        assert_eq!(w.post(port, path, bad)["type"], "error", "{bad}");
    }
    assert!(launch.plans.lock().unwrap().is_empty());

    let v = w.post(port, path, body);
    assert_eq!(v["type"], "started", "{v}");
    let v = w.setup(port);
    assert_eq!(v["job"]["state"], "running", "{v}");
    assert_eq!(v["job"]["action"], "install");
    let again = w.post(port, path, r#"{"tool":"claude","action":"login"}"#);
    assert_eq!(again["type"], "error");
    assert!(
        again["message"].as_str().unwrap().contains("진행 중"),
        "{again}"
    );
    launch.release.store(true, Ordering::SeqCst);
    let v = w.settled(port);
    assert_eq!(v["job"]["state"], "done", "{v}");
    assert_eq!(state(&v, "gh")["state"], "ok", "{v}");
    assert_eq!(runs.load(Ordering::SeqCst), 2);
    {
        let plans = launch.plans.lock().unwrap();
        assert_eq!(plans.len(), 1);
        assert_eq!(
            plans[0].program.as_deref(),
            Some(tools.join("winget.exe").as_path())
        );
        assert_eq!(
            &plans[0].args[..4],
            ["install", "--id", "GitHub.cli", "--exact"]
        );
    }

    let v = w.post(port, path, r#"{"tool":"claude","action":"login"}"#);
    assert_eq!(v["type"], "started", "{v}");
    let v = w.setup(port);
    assert_eq!(v["job"]["state"], "running", "{v}");
    assert_eq!(v["job"]["message"], install::wait_browser());
    assert_eq!(
        (v["job"]["window"].as_bool(), v["job"]["fallback"].as_bool()),
        (Some(false), Some(false))
    );
    assert_eq!(
        w.post(port, path, r#"{"tool":"claude","action":"login"}"#)["type"],
        "error"
    );
    assert_eq!(
        w.post(port, path, r#"{"tool":"gh","action":"login_window"}"#)["type"],
        "error"
    );
    let early = w.post(port, path, r#"{"tool":"claude","action":"login_window"}"#);
    assert_eq!(early["type"], "error", "{early}");
    assert!(
        early["message"].as_str().unwrap().contains("1분"),
        "{early}"
    );
    server.age_setup_job(super::setup::FALLBACK_AFTER);
    assert_eq!(w.setup(port)["job"]["fallback"], true);
    let v = w.post(port, path, r#"{"tool":"claude","action":"login_window"}"#);
    assert_eq!(v["type"], "started", "{v}");
    let v = w.settled(port);
    assert_eq!(v["job"]["state"], "done", "{v}");
    assert_eq!(v["job"]["message"], "로그인됨");
    assert_eq!(v["job"]["window"], true);
    assert_eq!(v["job"]["fallback"], false);
    assert_eq!(
        w.post(port, path, r#"{"tool":"claude","action":"login_window"}"#)["type"],
        "error"
    );
    let plans = launch.plans.lock().unwrap();
    assert_eq!(plans.len(), 3);
    for p in &plans[1..] {
        assert_eq!(p.program.as_deref(), Some(claude_exe.as_path()));
        assert_eq!(p.args, ["auth", "login"]);
    }
    assert_eq!(plans[1].window, Window::Quiet, "첫 길은 창 없이");
    assert_eq!(plans[2].window, Window::Console, "창 길은 보이는 창");
    assert!(
        fake.calls
            .lock()
            .unwrap()
            .iter()
            .all(|r| matches!(r, Request::KnowledgeShow | Request::ServiceList))
    );
}

#[test]
fn 기록에_남길_이름은_그_저장소의_설정에만_적는다() {
    let t = temp("이름");
    let knowledge = t.0.join(r"문서\가나 상회 지식 저장소");
    let code = t.0.join(r"코드 저장소\결제 서비스");
    nameless_repo(&knowledge);
    nameless_repo(&code);
    let fake = Arc::new(Fake {
        repo: knowledge.clone(),
        services: vec![ServiceRepo {
            name: "결제".into(),
            repo: code.to_string_lossy().into_owned(),
            created_at: String::new(),
            updated_at: String::new(),
        }],
        calls: Mutex::default(),
    });
    let checker: super::Checker = Arc::new(|_| vec![]);
    let server = Server::start_inner(
        Arc::clone(&fake) as Arc<dyn Source>,
        None,
        super::REQUEST_DEADLINE,
        checker,
        Arc::new(NoLaunch),
    )
    .unwrap();
    let port = server.port;
    let w = window(&server);
    let path = super::setup::IDENTITY_PATH;
    assert_eq!(path, "/api/setup/identity");
    let json = "Content-Type: application/json";
    let ok = r#"{"name":"박 대표","email":"boss@example.invalid"}"#;
    assert_eq!(
        send(port, "POST", path, &[&w.cookie, &w.origin, json], Some(ok)).status,
        401
    );
    assert_eq!(
        send(port, "POST", path, &[&w.cookie, &w.key, json], Some(ok)).status,
        403
    );
    assert_eq!(
        send(
            port,
            "POST",
            path,
            &[&w.cookie, &w.key, &w.origin, "Content-Type: text/plain"],
            Some(ok)
        )
        .status,
        415
    );
    for bad in [
        r#"{"name":"a","email":"a@b","path":"C:\\Windows"}"#,
        r#"{"name":"a","email":"a@b","global":true}"#,
        r#"{"name":"a"}"#,
    ] {
        let g = send(
            port,
            "POST",
            path,
            &[&w.cookie, &w.key, &w.origin, json],
            Some(bad),
        );
        assert_eq!(g.status, 400, "{bad}: {}", g.body);
    }
    for bad in [
        r#"{"name":"박 대표","email":"메일 없음"}"#,
        r#"{"name":"줄\n바꿈","email":"a@b"}"#,
        r#"{"name":"<b>","email":"a@b"}"#,
        r#"{"name":" ","email":"a@b"}"#,
        r#"{"service":"없는 서비스","name":"a","email":"a@b"}"#,
    ] {
        assert_eq!(w.post(port, path, bad)["type"], "error", "{bad}");
    }
    assert_eq!(git(&knowledge, &["config", "--local", "user.name"]), "");

    let v = w.post(port, path, ok);
    assert_eq!(v["type"], "saved", "{v}");
    assert_eq!(
        git(&knowledge, &["config", "--local", "user.name"]),
        "박 대표"
    );
    assert_eq!(
        git(&knowledge, &["config", "--local", "user.email"]),
        "boss@example.invalid"
    );
    assert_eq!(git(&code, &["config", "--local", "user.name"]), "");
    let v = w.post(port, path, r#"{"name":"다른 사람","email":"x@y"}"#);
    assert_eq!(v["type"], "error");
    assert_eq!(
        git(&knowledge, &["config", "--local", "user.name"]),
        "박 대표"
    );

    let name = r#"김 "개발" \팀 [include] path = x"#;
    let email = r#"dev\"q"@example.invalid"#;
    let body = serde_json::json!({ "service": "결제", "name": name, "email": email }).to_string();
    let v = w.post(port, path, &body);
    assert_eq!(v["type"], "saved", "{v}");
    assert_eq!(git(&code, &["config", "--local", "user.name"]), name);
    assert_eq!(git(&code, &["config", "--local", "user.email"]), email);
    assert_eq!(
        git(&code, &["config", "--local", "--get-all", "include.path"]),
        ""
    );
    let cfg = std::fs::read_to_string(code.join(".git").join("config")).unwrap();
    assert!(!cfg.contains("\n[include"), "{cfg}");
}

#[test]
fn 점검표의_줄은_띄울_경로와_인자를_화면에_주지_않는다() {
    let mut it = row("claude", State::Login);
    it.login = install::login_plan(
        "claude",
        Path::new(r"C:\Users\박 대표\.local\bin\claude.exe"),
    );
    let v = serde_json::to_value(&it).unwrap();
    assert_eq!(v["login"]["shown"], "claude auth login");
    assert_eq!(v["login"]["wait"], install::wait_browser());
    assert!(v["login"].get("status").is_none());
    assert!(v["login"].get("program").is_none());
    assert!(v["login"].get("args").is_none());
    assert_eq!(v["login"]["action"], "login");
    let _ = ready::Scope::default();
}

#[test]
fn 준비_점검_화면은_html_글을_쓰지_않고_도구_이름과_동작만_보낸다() {
    let (ty, js) = super::page("/setup.js").unwrap();
    assert!(ty.starts_with("text/javascript"));
    for bad in [
        "innerHTML",
        "outerHTML",
        "insertAdjacentHTML",
        "document.write",
        "eval(",
        "new Function",
        "@import",
        "http://",
    ] {
        assert!(!js.contains(bad), "setup.js에 {bad}");
    }
    assert!(js.contains("post('/api/setup/run', { tool: it.id, action })"));
    for a in ["'install'", "'login'", "'login_window'"] {
        assert!(js.contains(a), "{a}");
    }
    assert_eq!(js.matches("/api/setup/run").count(), 1);
    assert!(js.contains("startsWith('https://')"));
    let html = include_str!("page/index.html");
    assert!(html.contains(r#"<script src="/setup.js" defer></script>"#));
    let app = super::page("/app.js").unwrap().1;
    assert!(!app.contains("function setupItem"));
}

#[test]
fn 데몬을_끌_때_도는_로그인을_끝낸다() {
    let t = temp("끄기");
    let claude_exe = t.0.join(r"박 대표\.local\bin\claude.exe");
    let claude2 = claude_exe.clone();
    let checker: super::Checker = Arc::new(move |_| {
        let mut claude = row("claude", State::Login);
        claude.login = install::login_plan("claude", &claude2);
        vec![claude]
    });
    let fake = Arc::new(Fake {
        repo: t.0.join("지식 저장소"),
        services: vec![],
        calls: Mutex::default(),
    });
    let launch = Arc::new(FakeLaunch::default());
    let server = Server::start_inner(
        Arc::clone(&fake) as Arc<dyn Source>,
        None,
        super::REQUEST_DEADLINE,
        checker,
        Arc::clone(&launch) as Arc<dyn Launch>,
    )
    .unwrap();
    let (port, path) = (server.port, super::setup::RUN_PATH);
    let w = window(&server);
    assert!(server.stop_setup(Duration::from_millis(10)));
    assert!(super::Web::default().stop_setup(Duration::from_millis(10)));
    w.settled(port);
    let v = w.post(port, path, r#"{"tool":"claude","action":"login"}"#);
    assert_eq!(v["type"], "started", "{v}");
    assert_eq!(w.setup(port)["job"]["state"], "running");

    let t0 = Instant::now();
    assert!(server.stop_setup(Duration::from_secs(5)));
    assert!(t0.elapsed() < Duration::from_secs(3), "{:?}", t0.elapsed());
    let v = w.settled(port);
    assert_eq!(v["job"]["state"], "failed", "{v}");
    assert_eq!(v["job"]["window"], false);
    {
        let plans = launch.plans.lock().unwrap();
        assert_eq!(plans.len(), 1, "창 길로 다시 띄우지 않았다");
        assert_eq!(plans[0].window, Window::Quiet);
    }
    assert_eq!(v["job"]["fallback"], true, "{v}");
    let v = w.post(port, path, r#"{"tool":"claude","action":"login_window"}"#);
    assert_eq!(v["type"], "started", "{v}");
    let v = w.settled(port);
    assert_eq!(v["job"]["state"], "done", "{v}");
    let plans = launch.plans.lock().unwrap();
    assert_eq!(plans.len(), 2);
    assert_eq!(plans[1].window, Window::Console);
    assert_eq!(plans[1].args, ["auth", "login"]);
}

#[test]
fn 창에서_로그인은_1분_뒤나_마치지_못했을_때만_보인다() {
    use super::setup::{FALLBACK_AFTER, JobState, fallback};
    use install::Action;
    let s = Duration::from_secs;
    assert_eq!(FALLBACK_AFTER, s(60));
    assert!(!fallback(Action::Login, false, JobState::Running, s(59)));
    assert!(fallback(Action::Login, false, JobState::Running, s(60)));
    assert!(fallback(Action::Login, false, JobState::Failed, s(3)));
    assert!(!fallback(Action::Login, false, JobState::Done, s(90)));
    assert!(
        !fallback(Action::Login, true, JobState::Running, s(90)),
        "이미 창 길"
    );
    assert!(!fallback(Action::Install, false, JobState::Running, s(90)));
}
