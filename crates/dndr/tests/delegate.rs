#[path = "../../dendra-core/src/scratch.rs"]
mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

struct World {
    home: PathBuf,
    data: PathBuf,
    code: PathBuf,
    log: PathBuf,
    fake: PathBuf,
    root: scratch::Scratch,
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

fn fake_claude() -> PathBuf {
    let bin = PathBuf::from(env!("CARGO_BIN_EXE_dndr"));
    let exe = bin
        .parent()
        .unwrap()
        .join("examples")
        .join(format!("fake_claude{}", std::env::consts::EXE_SUFFIX));
    if !exe.is_file() {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let st = Command::new(cargo)
            .args(["build", "-p", "dndr", "--example", "fake_claude"])
            .status()
            .expect("cargo build --example fake_claude");
        assert!(st.success());
    }
    assert!(exe.is_file(), "가짜 claude가 없습니다: {}", exe.display());
    exe
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn world() -> World {
    let root = scratch::Scratch::new("맡긴 일");
    let home = root.join(dendra_core::paths::native(r"홈 폴더\김 직원"));
    std::fs::create_dir_all(home.join(".claude")).unwrap();
    let code = root.join(dendra_core::paths::native(r"코드 저장소\맡긴 일 앱"));
    std::fs::create_dir_all(&code).unwrap();
    let data = root.join(dendra_core::paths::native(r"데이터 폴더\Dendra 자료"));
    let log = root.join("가짜 claude 기록.jsonl");
    World {
        home,
        data,
        code,
        log,
        fake: fake_claude(),
        root,
    }
}

fn env(c: &mut Command, w: &World) {
    c.env("USERPROFILE", &w.home)
        .env("HOME", &w.home)
        .env("DENDRA_USER_HOME", &w.home)
        .env(dendra_core::adapter::claude::ENV_EXE, &w.fake)
        .env("FAKE_CLAUDE_LOG", &w.log)
        .env("DENDRA_BROWSER", "none")
        .env_remove(dendra_core::paths::ENV_HOME)
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("ANTHROPIC_AUTH_TOKEN")
        .env_remove("CLAUDE_CODE_OAUTH_TOKEN");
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

fn line(directive: &str, argv: &[&str]) -> String {
    format!("{directive} {}", serde_json::to_string(argv).unwrap())
}

fn log(w: &World) -> (usize, Vec<String>) {
    let mut opens = 0;
    let mut messages = Vec::new();
    for l in std::fs::read_to_string(&w.log).unwrap_or_default().lines() {
        let v: Value = serde_json::from_str(l).unwrap();
        if v.get("args").is_some() {
            opens += 1;
        }
        if let Some(m) = v.get("message").and_then(Value::as_str) {
            messages.push(m.to_string());
        }
    }
    (opens, messages)
}

fn wait_file(p: &Path) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !p.exists() {
        assert!(
            Instant::now() < deadline,
            "{}이(가) 생기지 않았다",
            p.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

const HEAD: &str = "[Dendra 알림: 맡긴 일의 결과]";
const UP: &str = "[Dendra 덧붙임: 이 턴이 맡긴 일]";

fn alive(pid: u32) -> bool {
    if cfg!(windows) {
        let o = Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
            .output()
            .expect("tasklist");
        String::from_utf8_lossy(&o.stdout).contains(&format!("\"{pid}\""))
    } else {
        Command::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .is_ok_and(|s| s.success())
    }
}

fn until(what: &str, cond: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !cond() {
        assert!(Instant::now() < deadline, "기다려도 되지 않았다: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn 맡긴_일은_따로_돌고_같은_턴에서_받거나_위로_가며_사람이_멈추면_함께_멈춘다() {
    let w = world();
    let _d = start(&w);
    let cwd = w.code.to_str().unwrap();
    let node = |title: &str| {
        let id = ok(&w, &["node", "add", "--kind", "request", "--title", title])
            .trim()
            .to_string();
        ok(&w, &["session", "start", &id, "--cwd", cwd]);
        id
    };
    let z = node("위 세션");
    let a = node("맡기는 세션");
    let b = node("맡는 세션");
    let file = |name: &str| w.root.join(name).display().to_string();

    let deny = line("FAKE_DENY", &["Bash", "Write"]);
    let o = dndr(
        &w,
        &[
            "session",
            "send",
            &a,
            &format!(
                "{}\n{}",
                line("FAKE_RUN", &["dndr", "session", "send", &b, &deny]),
                line("FAKE_RUN", &["dndr", "session", "wait", "--timeout", "60"]),
            ),
        ],
    );
    let out = text(&o);
    assert!(o.status.success(), "{out}");
    assert!(out.contains("맡긴 일 1번: 노드"), "{out}");
    assert_eq!(out.matches("FAKE_RUN 종료 0").count(), 2, "{out}");
    assert!(
        out.contains(&format!("맡긴 일 1번(노드 {a} → 노드 {b}")),
        "{out}"
    );
    assert!(
        out.contains("막힘") && out.contains("(Bash, Write)"),
        "{out}"
    );
    assert!(!out.contains(UP), "{out}");
    assert_eq!(log(&w).0, 2);

    let (b_on, b_go) = (file("B가 도는 중"), file("B 끝내기"));
    let o = dndr(
        &w,
        &[
            "session",
            "send",
            &a,
            &format!(
                "{}\nFAKE_WAIT_FILE {b_on}",
                line(
                    "FAKE_RUN",
                    &[
                        "dndr",
                        "session",
                        "send",
                        &b,
                        &format!("FAKE_TOUCH {b_on}\nFAKE_WAIT_FILE {b_go}"),
                    ]
                ),
            ),
        ],
    );
    let out = text(&o);
    assert!(o.status.success(), "{out}");
    assert!(out.contains(UP), "{out}");
    assert!(
        out.contains(&format!("맡긴 일 2번(노드 {b} \"맡는 세션\"에 맡긴 일")),
        "{out}"
    );
    assert!(
        out.contains("맡아 하는 중. 결과는 사람이 받습니다"),
        "{out}"
    );
    std::fs::write(&b_go, "").unwrap();
    let o = dndr(&w, &["session", "wait", "2", "--timeout", "60"]);
    let out = text(&o);
    assert!(o.status.success(), "{out}");
    assert!(out.contains("): 끝남"), "{out}");
    assert_eq!(log(&w).0, 4);

    let (a_on, b_on, pid_file) = (
        file("A가 도는 중"),
        file("B가 다시 도는 중"),
        file("B의 자식 pid"),
    );
    let child: Vec<&str> = if cfg!(windows) {
        vec!["ping", "-n", "120", "127.0.0.1"]
    } else {
        vec!["sleep", "120"]
    };
    let b_msg = format!(
        "{}\nFAKE_HOLD {b_on}",
        line(&format!("FAKE_SPAWN_PID {pid_file}"), &child)
    );
    let a_msg = format!(
        "{}\nFAKE_HOLD {a_on}",
        line("FAKE_RUN", &["dndr", "session", "send", &b, &b_msg])
    );
    let w2 = &w;
    let a2 = a.clone();
    let out = std::thread::scope(|s| {
        let h = s.spawn(move || dndr(w2, &["session", "send", &a2, &a_msg]));
        wait_file(Path::new(&a_on));
        wait_file(Path::new(&b_on));
        let pid: u32 = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(alive(pid), "B의 자식이 떠 있어야 한다");
        ok(&w, &["session", "interrupt", &a]);
        (h.join().unwrap(), pid)
    });
    let (o, pid) = out;
    assert_eq!(o.status.code(), Some(4), "{}", text(&o));
    assert!(!text(&o).contains(UP), "{}", text(&o));
    let o = dndr(&w, &["session", "wait", "3", "--timeout", "60"]);
    let out = text(&o);
    assert_eq!(o.status.code(), Some(4), "{out}");
    assert!(out.contains("중단됨(aborted_streaming)"), "{out}");
    until("B의 자식이 끝남", || !alive(pid));
    ok(&w, &["session", "send", &a, "멈춘 뒤"]);
    let last = log(&w).1.last().unwrap().clone();
    assert!(
        last.starts_with("<dendra-note>") && last.ends_with("\n멈춘 뒤"),
        "{last}"
    );
    assert!(last.contains("이번 답은 한국어로"), "{last}");
    assert_eq!(log(&w).0, 7);

    let go = file("B 셋째 끝내기");
    let b_msg = format!("FAKE_WAIT_FILE {go}");
    let a_msg = line("FAKE_RUN", &["dndr", "session", "send", &b, &b_msg]);
    let out = ok(
        &w,
        &[
            "session",
            "send",
            &z,
            &line("FAKE_RUN", &["dndr", "session", "send", &a, &a_msg]),
        ],
    );
    assert!(out.contains("맡긴 일 4번"), "{out}");
    let o = dndr(&w, &["session", "wait", "4", "--timeout", "60"]);
    let out = text(&o);
    assert!(o.status.success(), "{out}");
    assert!(out.contains("맡긴 일 5번"), "{out}");
    assert!(
        out.contains(&format!("결과는 이 턴에 일을 준 노드 {z}이(가) 받습니다")),
        "{out}"
    );
    std::fs::write(&go, "").unwrap();
    let o = dndr(&w, &["session", "wait", "5", "--timeout", "60"]);
    assert!(o.status.success(), "{}", text(&o));
    let opens = log(&w).0;
    assert_eq!(opens, 10);
    let ready = || {
        let v: Value = serde_json::from_str(&ok(&w, &["schedule", "list", "--json"])).unwrap();
        v["ready"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| {
                r["source_ref"]
                    .as_str()
                    .is_some_and(|s| s.starts_with("맡긴 일 결과 이어가기"))
            })
            .map(|r| r["id"].as_i64().unwrap())
    };
    until("이어가기를 올림", || ready().is_some());
    assert_eq!(log(&w).0, opens);
    let id = ready().unwrap().to_string();
    ok(&w, &["schedule", "start", &id]);
    until("위의 이어가기 턴", || log(&w).0 > opens);
    until("위의 턴이 받은 메시지", || {
        log(&w)
            .1
            .last()
            .is_some_and(|m| m.ends_with("사람이 쓴 글이 아닙니다."))
    });
    let got = log(&w).1.last().unwrap().clone();
    assert!(got.starts_with(HEAD), "{got}");
    assert!(got.contains("맡긴 일 5번"), "{got}");
    assert!(
        got.ends_with("하던 일을 이어 가십시오. 사람이 쓴 글이 아닙니다."),
        "{got}"
    );
}
