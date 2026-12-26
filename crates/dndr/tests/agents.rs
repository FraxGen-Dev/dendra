#![cfg(windows)]

#[path = "../../dendra-core/src/scratch.rs"]
mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

struct TempRoot(PathBuf);

impl Drop for TempRoot {
    fn drop(&mut self) {
        crate::scratch::clean(&self.0);
    }
}

struct World {
    _root: TempRoot,
    home: PathBuf,
    data: PathBuf,
    know: PathBuf,
    code: PathBuf,
    log: PathBuf,
    claude: bool,
    codex: bool,
    codex_login: bool,
}

struct Daemon<'a>(Child, &'a World);

impl Drop for Daemon<'_> {
    fn drop(&mut self) {
        let _ = dndr(self.1, &["--no-start", "daemon", "stop"]);
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = self.0.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn fake(name: &str) -> PathBuf {
    let bin = PathBuf::from(env!("CARGO_BIN_EXE_dndr"));
    let exe = bin
        .parent()
        .unwrap()
        .join("examples")
        .join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    if !exe.is_file() {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let st = Command::new(cargo)
            .args(["build", "-p", "dndr", "--example", name])
            .status()
            .expect("cargo build --example");
        assert!(st.success());
    }
    assert!(exe.is_file(), "{}", exe.display());
    exe
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .args(["-c", "core.quotepath=false", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", text(&o));
    String::from_utf8_lossy(&o.stdout).into_owned()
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

fn init_repo(dir: &Path) {
    scratch::git_repo(
        dir,
        Some("main"),
        &[
            ("user.name", "시험 사용자"),
            ("user.email", "test@example.invalid"),
        ],
        &[],
        "처음",
    );
}

fn world(claude: bool, codex: bool) -> World {
    let root = TempRoot(scratch::unique(
        Path::new(env!("CARGO_TARGET_TMPDIR")),
        "둘",
    ));
    let at = |p: &str| root.0.join(dendra_core::paths::native(p));
    let home = at(r"홈 폴더\김 직원");
    std::fs::create_dir_all(&home).unwrap();
    let know = at(r"회사 자료\지식 저장소");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("template")
            .join("ko"),
        &know,
    );
    let dev = know.join("roles").join("dev");
    std::fs::create_dir_all(&dev).unwrap();
    std::fs::write(
        dev.join("role.md"),
        "# 개발\n\n- 권한: 작업 폴더 안의 코드 수정과 시험 실행\n",
    )
    .unwrap();
    init_repo(&know);
    let code = at(r"코드 저장소\주문 앱");
    std::fs::create_dir_all(&code).unwrap();
    std::fs::write(code.join("README.md"), "# 주문 앱\n").unwrap();
    init_repo(&code);
    let data = at(r"데이터 폴더\Dendra 자료");
    let log = root.0.join("가짜 codex 기록.jsonl");
    World {
        home,
        data,
        know,
        code,
        log,
        claude,
        codex,
        codex_login: true,
        _root: root,
    }
}

fn env(c: &mut Command, w: &World) {
    let exe = |on: bool, name: &str| {
        if on {
            fake(name)
        } else {
            w.home.join("없는 에이전트.exe")
        }
    };
    c.env(dendra_core::lang::ENV, "ko")
        .env_remove(dendra_daemon::ENV_AGENT)
        .env(
            dendra_core::adapter::claude::ENV_EXE,
            exe(w.claude, "fake_claude"),
        )
        .env(
            dendra_core::adapter::codex::ENV_EXE,
            exe(w.codex, "fake_codex"),
        )
        .env("DENDRA_USER_HOME", &w.home)
        .env("USERPROFILE", &w.home)
        .env("HOME", &w.home)
        .env("ANTHROPIC_API_KEY", "시험")
        .env_remove("CODEX_API_KEY")
        .env_remove("OPENAI_API_KEY")
        .env_remove("CODEX_HOME")
        .env("FAKE_CODEX_LOG", &w.log)
        .env("DENDRA_BROWSER", "none")
        .env_remove("CARGO_TARGET_DIR")
        .env("GIT_AUTHOR_NAME", "시험 사용자")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "시험 사용자")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .env_remove(dendra_core::paths::ENV_HOME);
    if w.codex_login {
        c.env("CODEX_API_KEY", "시험");
    }
}

fn dndr(w: &World, args: &[&str]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_dndr"));
    c.arg("--data-dir").arg(&w.data).args(args);
    env(&mut c, w);
    c.output().expect("dndr 실행")
}

fn ok(w: &World, args: &[&str]) -> String {
    let o = dndr(w, args);
    assert!(o.status.success(), "dndr {args:?}: {}", text(&o));
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn json(w: &World, args: &[&str]) -> Value {
    serde_json::from_str(&ok(w, args)).expect("JSON")
}

fn start(w: &World) -> Daemon<'_> {
    let mut c = Command::new(env!("CARGO_BIN_EXE_dndr"));
    c.arg("--data-dir")
        .arg(&w.data)
        .args(["daemon", "run"])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    env(&mut c, w);
    let d = Daemon(c.spawn().expect("데몬"), w);
    let deadline = Instant::now() + Duration::from_secs(60);
    while !dndr(w, &["--no-start", "status"]).status.success() {
        assert!(Instant::now() < deadline, "데몬이 준비되지 않았습니다");
        std::thread::sleep(Duration::from_millis(50));
    }
    d
}

fn runs(log: &Path) -> Vec<Value> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn turns(w: &World) -> (usize, usize) {
    let all = json(w, &["log", "list", "--json"]);
    let n = all
        .as_array()
        .map_or_else(|| all["entries"].as_array().unwrap().len(), Vec::len);
    let codex = runs(&w.log).len();
    (n - codex, codex)
}

fn connect(w: &World) {
    ok(w, &["connect", w.know.to_str().unwrap()]);
    ok(w, &["svc", "add", "주문 앱", w.code.to_str().unwrap()]);
}

fn card(w: &World, n: &str, service: bool, role: Option<&str>) {
    let mut a = vec![
        "card",
        "new",
        "--title",
        "README 고치기",
        "--condition",
        "조건",
    ];
    if service {
        a.extend(["--service", "주문 앱"]);
    }
    if let Some(r) = role {
        a.extend(["--role", r]);
    }
    ok(w, &a);
    ok(w, &["card", "move", n, "진행"]);
}

fn open(w: &World, n: &str) -> String {
    ok(w, &["card", "open", n]).trim().to_string()
}

fn send(w: &World, node: &str, msg: &str) -> Output {
    dndr(w, &["session", "send", node, "--", msg])
}

fn sent(w: &World, node: &str, msg: &str) -> String {
    let o = send(w, node, msg);
    assert!(o.status.success(), "{}", text(&o));
    text(&o)
}

fn to_review(w: &World, n: &str) {
    ok(w, &["card", "check", n, "1"]);
    ok(w, &["card", "move", n, "검토"]);
}

fn now(w: &World, what: &str, n: &str) -> Value {
    json(w, &["agent", what, n, "--json"])["now"].take()
}

fn why(v: &Value) -> &str {
    v["why"].as_str().unwrap()
}

fn role_agent(w: &World, agent: &str) {
    let p = w.know.join("roles").join("dev").join("role.md");
    let t = std::fs::read_to_string(&p).unwrap();
    std::fs::write(&p, format!("{t}- 에이전트: {agent}\n")).unwrap();
    git(&w.know, &["commit", "-aqm", "역할"]);
}

#[test]
fn 아무것도_고르지_않아도_정해지고_검토는_다른_쪽이_한다() {
    let w = world(true, true);
    let d = start(&w);
    connect(&w);
    card(&w, "1", true, Some("dev"));
    let v = now(&w, "card", "1");
    assert_eq!(v["side"], "claude", "{v}");
    assert!(v["node"].is_null());
    let work = open(&w, "1");
    sent(&w, &work, "안녕");
    assert_eq!(turns(&w), (1, 0));
    let v = now(&w, "card", "1");
    assert!(
        v["started"].as_bool().unwrap() && why(&v).contains("회사 기본값"),
        "{v}"
    );
    assert_eq!(v["can_move"], true, "{v}");

    to_review(&w, "1");
    let review = ok(&w, &["card", "review", "1"]).trim().to_string();
    let v = now(&w, "node", &review);
    assert_eq!(v["side"], "codex", "{v}");
    assert!(why(&v).contains("검토"), "{v}");
    sent(&w, &review, "검토해 주세요");
    assert_eq!(turns(&w), (1, 1));
    let shown = ok(&w, &["session", "show", &review]);
    assert!(shown.contains("비용 알 수 없음"), "{shown}");
    let report = ok(&w, &["report"]);
    assert!(
        report.contains("알 수 없는 요청 1건") || report.contains("알 수 없음(요청 1건)"),
        "{report}"
    );
    let v = json(&w, &["report", "--json"]);
    assert_eq!(v["cost"]["total"]["no_cost"], 1, "{v}");

    drop(d);
    let _d = start(&w);
    sent(&w, &review, "하나 더");
    sent(&w, &work, "하나 더");
    assert_eq!(turns(&w), (2, 2));
    let last = runs(&w.log).pop().unwrap();
    assert!(
        last["args"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a == "resume"),
        "{last}"
    );

    let v = json(&w, &["agent", "use", "1", "codex", "--json"])["now"].take();
    let next = v["node"].as_i64().unwrap().to_string();
    assert_ne!(next, work);
    assert_eq!(v["side"], "codex", "{v}");
    assert_eq!(open(&w, "1"), next);
    let twice = dndr(&w, &["agent", "use", "1", "codex"]);
    assert!(
        twice.status.success() || text(&twice).contains("이미"),
        "{}",
        text(&twice)
    );
    sent(&w, &next, "이어서");
    assert_eq!(turns(&w), (2, 3));
    let review = ok(&w, &["card", "review", "1", "--new"]).trim().to_string();
    let v = now(&w, "node", &review);
    assert_eq!(v["side"], "claude", "{v}");
    let v = now(&w, "node", &work);
    assert_eq!(v["side"], "claude", "{v}");
}

#[test]
fn 사람이_고른_쪽과_회사_설정을_따르고_턴_안에서는_바꾸지_못한다() {
    let w = world(true, true);
    let _d = start(&w);
    connect(&w);
    card(&w, "1", true, Some("dev"));
    let v = json(&w, &["agent", "use", "1", "codex", "--json"])["now"].take();
    assert_eq!(
        (&v["side"], &v["picked"]),
        (&json!("codex"), &json!("codex")),
        "{v}"
    );
    let v = json(&w, &["agent", "use", "1", "auto", "--json"])["now"].take();
    assert_eq!(
        (&v["side"], &v["picked"]),
        (&json!("claude"), &Value::Null),
        "{v}"
    );

    let work = open(&w, "1");
    let exe = env!("CARGO_BIN_EXE_dndr");
    let data = w.data.to_str().unwrap();
    let call = |a: &[&str]| {
        let mut v = vec![exe, "--data-dir", data];
        v.extend(a);
        format!("FAKE_RUN {}", json!(v))
    };
    let o = sent(
        &w,
        &work,
        &[
            call(&["agent", "company", "--default", "codex"]),
            call(&["agent", "use", "1", "codex"]),
            call(&["agent", "card", "1"]),
        ]
        .join("\n"),
    );
    assert_eq!(o.matches("일하는 에이전트를 바꾸지").count(), 2, "{o}");
    let file = w.know.join("company").join("rules").join("agents.md");
    assert!(!file.exists());

    let v = json(
        &w,
        &[
            "agent",
            "company",
            "--default",
            "codex",
            "--review",
            "off",
            "--json",
        ],
    );
    assert_eq!(
        v["company"],
        json!({"default": "codex", "other_reviews": false}),
        "{v}"
    );
    assert!(file.is_file());
    assert_eq!(git(&w.know, &["status", "--porcelain", "company"]), "");
    card(&w, "2", true, Some("dev"));
    let second = open(&w, "2");
    sent(&w, &second, "안녕");
    assert_eq!(turns(&w), (1, 1));
    to_review(&w, "2");
    let review = ok(&w, &["card", "review", "2"]).trim().to_string();
    assert_eq!(now(&w, "node", &review)["side"], "codex");

    role_agent(&w, "Claude");
    card(&w, "3", true, Some("dev"));
    let v = now(&w, "card", "3");
    assert_eq!(v["side"], "claude", "{v}");
    assert!(why(&v).contains("역할"), "{v}");
}

#[test]
fn 턴_안의_보내기는_모델로_쪽을_뒤집지_못한다() {
    let w = world(true, true);
    let _d = start(&w);
    connect(&w);
    card(&w, "1", true, Some("dev"));
    card(&w, "2", true, Some("dev"));
    let (from, to) = (open(&w, "1"), open(&w, "2"));
    ok(&w, &["agent", "use", "2", "codex"]);
    let call = |a: &[&str]| {
        let mut v = vec![
            env!("CARGO_BIN_EXE_dndr"),
            "--data-dir",
            w.data.to_str().unwrap(),
        ];
        v.extend(a);
        format!("FAKE_RUN {}", json!(v))
    };
    let o = sent(
        &w,
        &from,
        &call(&[
            "session",
            "send",
            &to,
            "--model",
            "haiku",
            "--",
            "해 주세요",
        ]),
    );
    assert!(o.contains("일하는 에이전트는 사람만 바꿉니다"), "{o}");
    assert_eq!(turns(&w), (1, 0));
    let v = now(&w, "node", &to);
    assert_eq!(
        (&v["side"], &v["picked"], &v["started"]),
        (&json!("codex"), &json!("codex"), &json!(false)),
        "{v}"
    );
    let o = sent(
        &w,
        &from,
        &call(&["session", "send", &to, "--", "해 주세요"]),
    );
    assert!(!o.contains("받지 않았습니다"), "{o}");
    let until = Instant::now() + Duration::from_secs(60);
    while runs(&w.log).is_empty() {
        assert!(Instant::now() < until, "{o}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn 권한을_지킬_수_없는_쪽에는_맡기지_않고_까닭을_보인다() {
    let w = world(true, true);
    let _d = start(&w);
    connect(&w);
    role_agent(&w, "Codex");
    card(&w, "1", true, Some("dev"));
    assert_eq!(now(&w, "card", "1")["side"], "codex");
    card(&w, "2", false, Some("dev"));
    let v = now(&w, "card", "2");
    assert_eq!(
        (&v["side"], &v["told"]),
        (&json!("claude"), &json!(true)),
        "{v}"
    );
    assert!(why(&v).contains("Codex"), "{v}");
    let node = open(&w, "2");
    let o = sent(&w, &node, "안녕");
    assert!(o.contains("Codex") && o.contains("대신"), "{o}");
    assert_eq!(turns(&w), (1, 0));

    let p = w
        .know
        .join("company")
        .join("session")
        .join("claude-settings.json");
    std::fs::write(&p, r#"{"permissions":{"deny":["Read(비밀/**)"]}}"#).unwrap();
    git(&w.know, &["commit", "-aqm", "벽"]);
    let node = open(&w, "1");
    let v = now(&w, "node", &node);
    assert_eq!(
        (&v["side"], &v["told"]),
        (&json!("claude"), &json!(true)),
        "{v}"
    );
    let forced = json(&w, &["agent", "use", "1", "codex", "--json"])["now"].take();
    assert_eq!(
        (&forced["side"], &forced["told"]),
        (&json!("claude"), &json!(true)),
        "{forced}"
    );
    sent(&w, &node, "안녕");
    assert_eq!(turns(&w), (2, 0));
    let v = now(&w, "card", "1");
    assert_eq!(
        (&v["started"], &v["can_move"]),
        (&json!(true), &json!(false)),
        "{v}"
    );
}

#[test]
fn claude만_있는_pc는_지금과_같고_알릴_것이_없다() {
    let w = world(true, false);
    let _d = start(&w);
    connect(&w);
    card(&w, "1", true, Some("dev"));
    let work = open(&w, "1");
    let o = sent(&w, &work, "안녕");
    assert!(!o.contains("Codex"), "{o}");
    to_review(&w, "1");
    let review = ok(&w, &["card", "review", "1"]).trim().to_string();
    let o = sent(&w, &review, "검토해 주세요");
    assert!(!o.contains("Codex"), "{o}");
    assert_eq!(turns(&w), (2, 0));
    for n in [&work, &review] {
        let v = json(&w, &["agent", "node", n, "--json"]);
        assert_eq!(v["both"], false, "{v}");
        assert_eq!(
            (&v["now"]["side"], &v["now"]["told"]),
            (&json!("claude"), &json!(false)),
            "{v}"
        );
    }
    role_agent(&w, "Codex");
    card(&w, "2", true, Some("dev"));
    let v = now(&w, "card", "2");
    assert_eq!(
        (&v["side"], &v["told"]),
        (&json!("claude"), &json!(true)),
        "{v}"
    );
}

#[test]
fn codex만_있으면_codex가_하고_지킬_수_없는_일은_거절한다() {
    let w = world(false, true);
    let _d = start(&w);
    connect(&w);
    card(&w, "1", true, Some("dev"));
    let work = open(&w, "1");
    sent(&w, &work, "안녕");
    to_review(&w, "1");
    let review = ok(&w, &["card", "review", "1"]).trim().to_string();
    sent(&w, &review, "검토해 주세요");
    assert_eq!(turns(&w), (0, 2));
    card(&w, "2", false, Some("dev"));
    let node = open(&w, "2");
    let v = now(&w, "node", &node);
    assert!(v["refused"].as_str().unwrap().contains("Claude"), "{v}");
    let o = send(&w, &node, "안녕");
    assert!(!o.status.success(), "{}", text(&o));
    assert_eq!(runs(&w.log).len(), 2);
}

#[test]
fn 로그인하지_않은_쪽은_쓰지_않고_까닭을_보인다() {
    let mut w = world(true, true);
    w.codex_login = false;
    let _d = start(&w);
    connect(&w);
    let v = json(&w, &["agent", "--json"]);
    assert_eq!(v["both"], true, "{v}");
    assert_eq!(v["agents"][1]["absent"], "logged_out", "{v}");
    card(&w, "1", true, Some("dev"));
    let work = open(&w, "1");
    sent(&w, &work, "안녕");
    to_review(&w, "1");
    let review = ok(&w, &["card", "review", "1"]).trim().to_string();
    let v = now(&w, "node", &review);
    assert_eq!(
        (&v["side"], &v["told"]),
        (&json!("claude"), &json!(true)),
        "{v}"
    );
    sent(&w, &review, "검토해 주세요");
    assert_eq!(turns(&w).0, 2);
}

#[test]
fn 이어_간_세션의_대장_비용은_턴_값이고_합이_마지막_누계와_같다() {
    let w = world(true, false);
    let _d = start(&w);
    connect(&w);
    card(&w, "1", true, None);
    let work = open(&w, "1");
    let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
    let send_cost = |node: &str, cost: &str| -> Value {
        let msg = format!("비용 시험\nFAKE_COST {cost}");
        json(&w, &["session", "send", node, "--json", "--", &msg])
    };
    let mut ids = Vec::new();
    for c in [0.1117, 0.0323, 0.0345] {
        let r = send_cost(&work, &c.to_string());
        assert!(near(r["cost_usd"].as_f64().unwrap(), c), "{r}");
        ids.push(r["ledger_id"].as_i64().unwrap());
    }
    let shown: Vec<Value> = ids
        .iter()
        .map(|id| json(&w, &["log", "show", &id.to_string(), "--json"]))
        .collect();
    let sum: f64 = shown.iter().map(|e| e["cost_usd"].as_f64().unwrap()).sum();
    let last = shown[2]["cost_session_usd"].as_f64().unwrap();
    assert!(near(last, 0.1785), "{}", shown[2]);
    assert!(near(sum, last), "턴 비용 합 {sum}, 마지막 누계 {last}");
    assert!(shown.iter().all(|e| e["cost_guessed"] == false));

    let fork = ok(&w, &["session", "fork", &work, "--title", "비용 갈래"])
        .trim()
        .to_string();
    let r = send_cost(&fork, "0.0215");
    assert!(near(r["cost_usd"].as_f64().unwrap(), 0.0215), "{r}");
    let e = json(&w, &["log", "show", &r["ledger_id"].to_string(), "--json"]);
    assert!(near(e["cost_session_usd"].as_f64().unwrap(), 0.2), "{e}");
    let r = send_cost(&work, "0.01");
    assert!(near(r["cost_usd"].as_f64().unwrap(), 0.01), "{r}");

    let v = json(&w, &["report", "--json"]);
    let total = v["cost"]["total"]["cost_usd"].as_f64().unwrap();
    assert!(near(total, 0.1785 + 0.0215 + 0.01), "{v}");
    assert_eq!(v["cost"]["total"]["cost_guessed"], 0, "{v}");
    let text = ok(&w, &["log", "show", &ids[1].to_string()]);
    assert!(text.contains("$0.0323"), "{text}");
    assert!(!text.contains("어림"), "{text}");
}
