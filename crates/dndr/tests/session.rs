//! ```text
//! cargo build --workspace
//! cargo test -p dndr --test session -- --ignored --test-threads=1
//! ```

#[path = "../../dendra-core/src/scratch.rs"]
mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;

const KO: (&str, &str) = (dendra_core::lang::ENV, "ko");

struct Daemon(Child, PathBuf);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        dendra_core::ipc::remove_socket_file(&self.1);
    }
}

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

fn dndr_cmd(dir: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_dndr"));
    c.envs([KO])
        .arg("--data-dir")
        .arg(dir)
        .arg("--no-start")
        .args(args);
    c
}

fn dndr(dir: &Path, args: &[&str]) -> Output {
    dndr_cmd(dir, args).output().expect("dndr 실행")
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let out = dndr(dir, args);
    assert!(
        out.status.success(),
        "dndr {args:?} 실패 {:?}: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("UTF-8 출력")
}

fn fails(dir: &Path, args: &[&str]) -> String {
    let out = dndr(dir, args);
    assert!(
        !out.status.success(),
        "dndr {args:?}가 성공하면 안 됩니다: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn json(dir: &Path, args: &[&str]) -> Value {
    serde_json::from_str(&ok(dir, args)).expect("JSON 출력")
}

fn start(dir: &Path) -> Daemon {
    let d = Daemon(
        Command::new(env!("CARGO_BIN_EXE_dndr"))
            .envs([KO])
            .arg("--data-dir")
            .arg(dir)
            .args(["daemon", "run"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("dndr daemon run 실행"),
        dir.to_path_buf(),
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    while !dndr(dir, &["status"]).status.success() {
        assert!(Instant::now() < deadline, "데몬이 준비되지 않았습니다");
        std::thread::sleep(Duration::from_millis(50));
    }
    d
}

fn setup(name: &str) -> (TempRoot, PathBuf, PathBuf) {
    let root = temp_root(name);
    let data = root
        .0
        .join(dendra_core::paths::native(r"회사 데이터\노드 저장소"));
    let cwd = root
        .0
        .join(dendra_core::paths::native(r"작업 폴더\서비스 가"));
    std::fs::create_dir_all(&cwd).unwrap();
    (root, data, cwd)
}

fn node_with_session(data: &Path, cwd: &Path, title: &str) -> String {
    let id = ok(data, &["node", "add", "--kind", "card", "--title", title])
        .trim()
        .to_string();
    let sid = ok(
        data,
        &["session", "start", &id, "--cwd", cwd.to_str().unwrap()],
    );
    assert_eq!(sid.trim().len(), 36, "세션 ID: {sid}");
    id
}

#[test]
fn 모델_없이_세션을_붙이고_잘못된_요청은_거부한다() {
    let (_root, data, cwd) = setup("세션 붙이기");
    let _d = start(&data);
    let id = node_with_session(&data, &cwd, "세션 카드");

    let info = json(&data, &["session", "show", &id, "--json"]);
    assert_eq!(info["node"]["provider"], "claude");
    assert!(info["running_pid"].is_null());
    assert_eq!(info["turns"].as_array().unwrap().len(), 0);
    let saved = info["node"]["cwd"].as_str().unwrap();
    assert!(
        saved.ends_with(&dendra_core::paths::native(r"작업 폴더\서비스 가")),
        "{saved}"
    );
    assert!(info["node"]["worktree"].is_null());

    fails(
        &data,
        &["session", "start", &id, "--cwd", cwd.to_str().unwrap()],
    );
    let other = ok(&data, &["node", "add", "--kind", "card", "--title", "둘째"])
        .trim()
        .to_string();
    let missing = cwd.join("없는 폴더");
    fails(
        &data,
        &[
            "session",
            "start",
            &other,
            "--cwd",
            missing.to_str().unwrap(),
        ],
    );
    fails(&data, &["session", "show", "999"]);

    let e = fails(&data, &["session", "fork", &id, "--title", "자식"]);
    assert!(e.contains("응답이 없어"), "{e}");
    let e = fails(&data, &["session", "send", &other, "안녕"]);
    assert!(e.contains("세션이 없습니다"), "{e}");
    let e = fails(&data, &["session", "interrupt", &id]);
    assert!(e.contains("진행 중인 턴이 없습니다"), "{e}");
    fails(&data, &["session", "stop", &id]);

    assert_eq!(
        dndr(&data, &["session", "send", &id]).status.code(),
        Some(2)
    );
    assert_eq!(
        dndr(&data, &["session", "send", &id, "--모름", "x"])
            .status
            .code(),
        Some(2)
    );

    let nodes: Value = json(&data, &["node", "list", "--json"]);
    assert_eq!(nodes.as_array().unwrap().len(), 2);
}

fn send(data: &Path, id: &str, extra: &[&str], message: &str) -> Value {
    let mut args = vec!["session", "send", id, "--model", "haiku", "--json"];
    args.extend_from_slice(extra);
    args.push(message);
    let r = json(data, &args);
    assert_eq!(r["outcome"], "completed", "{r}");
    assert_eq!(r["is_error"], false, "{r}");
    eprintln!(
        "노드 {id}: {:?} → {} (${})",
        message, r["text"], r["cost_usd"]
    );
    r
}

const NO_TOOLS: &[&str] = &["--tools", ""];
const LIST: &str = "지금까지 기억한 단어를 쉼표로 나열만 해.";

#[test]
#[ignore = "모델(haiku)을 부른다. cargo test -p dndr --test session -- --ignored"]
fn 모델_fork한_자식은_부모_맥락을_기억하고_부모는_자식의_메시지를_모른다() {
    let (_root, data, cwd) = setup("fork");
    let _d = start(&data);
    let parent = node_with_session(&data, &cwd, "부모 카드");

    let r1 = send(
        &data,
        &parent,
        NO_TOOLS,
        "기억할 단어는 '사과'다. '알겠다'라고만 답해.",
    );
    let first_end = r1["assistant_uuids"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .as_str()
        .unwrap()
        .to_string();

    let child = ok(&data, &["session", "fork", &parent, "--title", "자식 카드"])
        .trim()
        .to_string();
    let p = json(&data, &["session", "show", &parent, "--json"]);
    let c = json(&data, &["session", "show", &child, "--json"]);
    assert_eq!(c["node"]["parent_id"].as_i64(), parent.parse().ok());
    assert_eq!(c["node"]["fork_point"], first_end.as_str());
    assert_ne!(
        c["node"]["native_session_id"],
        p["node"]["native_session_id"]
    );
    assert_eq!(c["node"]["cwd"], p["node"]["cwd"]);
    assert!(c["node"]["worktree"].is_null());
    assert_eq!(c["turns"].as_array().unwrap().len(), 0);

    let cr = send(
        &data,
        &child,
        NO_TOOLS,
        "두 번째 단어 '포도'도 기억해. '알겠다'라고만 답해.",
    );
    assert_eq!(cr["session_id"], c["node"]["native_session_id"]);
    let r = send(&data, &child, NO_TOOLS, LIST);
    let t = r["text"].as_str().unwrap();
    assert!(t.contains("사과") && t.contains("포도"), "자식: {t}");

    let r = send(&data, &parent, NO_TOOLS, LIST);
    let t = r["text"].as_str().unwrap();
    assert!(t.contains("사과") && !t.contains("포도"), "부모: {t}");

    send(
        &data,
        &parent,
        NO_TOOLS,
        "세 번째 단어 '배'도 기억해. '알겠다'라고만 답해.",
    );
    let mid = ok(
        &data,
        &[
            "session",
            "fork",
            &parent,
            "--title",
            "중간 자식",
            "--at",
            &first_end,
        ],
    )
    .trim()
    .to_string();
    let r = send(&data, &mid, NO_TOOLS, LIST);
    let t = r["text"].as_str().unwrap();
    assert!(
        t.contains("사과") && !t.contains("배") && !t.contains("포도"),
        "중간 자식: {t}"
    );

    let r = send(&data, &parent, NO_TOOLS, LIST);
    let t = r["text"].as_str().unwrap();
    assert!(
        t.contains("사과") && t.contains("배") && !t.contains("포도"),
        "부모: {t}"
    );

    for n in [&parent, &child, &mid] {
        let s = json(&data, &["session", "show", n, "--json"]);
        assert!(s["running_pid"].is_null(), "{s}");
    }
    let nodes = json(&data, &["node", "list", "--json"]);
    let kids = nodes
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["parent_id"].as_i64() == parent.parse().ok())
        .count();
    assert_eq!(kids, 2);
}

#[derive(Clone, Copy, Debug)]
enum Halt {
    Interrupt,
    Stop,
    ClientGone,
}

const SHELL: &str = if cfg!(windows) { "PowerShell" } else { "Bash" };

const LONG_CMD: &str = if cfg!(windows) {
    "ping -n 60 127.0.0.1"
} else {
    "tail -f /dev/null"
};
const LONG_EXE: &str = if cfg!(windows) { "PING.EXE" } else { "tail" };

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=시험 사용자",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(["-c", "commit.gpgsign=false"])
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

struct ProjectDir(Option<PathBuf>);

impl Drop for ProjectDir {
    fn drop(&mut self) {
        if let Some(p) = &self.0
            && p.exists()
            && let Err(e) = std::fs::remove_dir_all(p)
        {
            eprintln!("시험 대화 기록 폴더를 지우지 못했다: {}: {e}", p.display());
        }
    }
}

fn run_role_session(name: &str) -> (TempRoot, PathBuf, Daemon, String, ProjectDir) {
    let root = temp_root(name);
    let know = root
        .0
        .join(dendra_core::paths::native(r"회사 자료\지식 저장소"));
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("template")
            .join("ko"),
        &know,
    );
    let role = know.join("roles").join("개발");
    std::fs::create_dir_all(&role).unwrap();
    std::fs::write(
        role.join("role.md"),
        "# 개발\n\n- 담당: 시험\n- 권한: 작업 폴더 안의 코드 수정과 시험 실행\n",
    )
    .unwrap();
    let code = root
        .0
        .join(dendra_core::paths::native(r"코드 저장소\주문 앱"));
    std::fs::create_dir_all(&code).unwrap();
    std::fs::write(code.join("README.md"), "# 주문 앱\n").unwrap();
    for r in [&know, &code] {
        git(r, &["init", "-q", "-b", "main"]);
        git(r, &["config", "user.name", "시험 사용자"]);
        git(r, &["config", "user.email", "test@example.invalid"]);
        git(r, &["add", "-A"]);
        git(r, &["commit", "-q", "-m", "처음"]);
    }
    let data = root
        .0
        .join(dendra_core::paths::native(r"회사 데이터\노드 저장소"));
    let d = start(&data);
    ok(&data, &["connect", know.to_str().unwrap()]);
    ok(&data, &["svc", "add", "주문 앱", code.to_str().unwrap()]);
    ok(
        &data,
        &[
            "card",
            "new",
            "--title",
            "핑 카드",
            "--service",
            "주문 앱",
            "--role",
            "개발",
            "--condition",
            "멈추면 남는 프로세스가 없다",
        ],
    );
    ok(&data, &["card", "move", "1", "진행"]);
    let id = ok(&data, &["card", "open", "1"]).trim().to_string();
    let info = json(&data, &["session", "show", &id, "--json"]);
    let wt = PathBuf::from(info["node"]["worktree"].as_str().expect("카드 worktree"));
    let projects = cfg!(windows).then(|| {
        dendra_core::adapter::claude::projects_dir().unwrap().join(
            dendra_core::adapter::claude::project_folder_name(
                &dendra_core::paths::final_path(&wt).unwrap(),
            ),
        )
    });
    (root, data, d, id, ProjectDir(projects))
}

fn halt_leaves_no_processes(halt: Halt) {
    use dendra_core::ipc::Process;
    use dendra_core::proc::{descendants, process_table};

    let (_root, data, _d, id, _projects) = run_role_session(&format!("정리 {halt:?}"));
    let allowed = format!("{SHELL}({LONG_CMD})");
    let prompt = format!("{SHELL} 도구로 다음 명령을 그대로 한 번 실행해: {LONG_CMD}");

    let mut sender = dndr_cmd(
        &data,
        &[
            "session",
            "send",
            &id,
            "--model",
            "haiku",
            "--tools",
            SHELL,
            "--allowed-tools",
            &allowed,
            "--json",
            &prompt,
        ],
    )
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();

    let deadline = Instant::now() + Duration::from_secs(120);
    let (claude_pid, tree) = loop {
        if let Some(st) = sender.try_wait().unwrap() {
            let out = sender.wait_with_output().unwrap();
            panic!(
                "{LONG_EXE}가 뜨기 전에 send가 끝났습니다({st}): {} {}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
        let info = json(&data, &["session", "show", &id, "--json"]);
        if let Some(pid) = info["running_pid"].as_u64() {
            let pid = pid as u32;
            let tree = descendants(&process_table().unwrap(), pid);
            if tree.iter().any(|p| p.exe.eq_ignore_ascii_case(LONG_EXE)) {
                break (pid, tree);
            }
        }
        assert!(Instant::now() < deadline, "{LONG_EXE}가 뜨지 않았습니다");
        std::thread::sleep(Duration::from_millis(500));
    };
    eprintln!("멈추기 전 claude.exe {claude_pid}의 하위 프로세스:");
    for p in &tree {
        eprintln!("  {} (부모 {}) {}", p.pid, p.parent_pid, p.exe);
    }
    let mut watched: Vec<(u32, String, Process)> = Vec::new();
    for (pid, exe) in std::iter::once((claude_pid, "claude.exe".to_string()))
        .chain(tree.iter().map(|p| (p.pid, p.exe.clone())))
    {
        if let Ok(h) = Process::open(pid) {
            watched.push((pid, exe, h));
        }
    }
    assert!(watched.len() >= 2, "프로세스를 열지 못했습니다");

    let verb = match halt {
        Halt::Interrupt => "interrupt",
        Halt::Stop => "stop",
        Halt::ClientGone => "클라이언트 종료",
    };
    let outcome = match halt {
        Halt::Interrupt | Halt::Stop => {
            ok(&data, &["session", verb, &id]);
            let deadline = Instant::now() + Duration::from_secs(60);
            while sender.try_wait().unwrap().is_none() {
                assert!(
                    Instant::now() < deadline,
                    "{verb} 뒤에도 send가 끝나지 않았습니다"
                );
                std::thread::sleep(Duration::from_millis(100));
            }
            let out = sender.wait_with_output().unwrap();
            assert_eq!(
                out.status.code(),
                Some(4),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            let r: Value = serde_json::from_slice(&out.stdout).unwrap();
            eprintln!("{verb} 결과: {r}");
            assert_eq!(r["is_error"], true);
            r["outcome"].as_str().unwrap().to_string()
        }
        Halt::ClientGone => {
            sender.kill().unwrap();
            sender.wait().unwrap();
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                let s = json(&data, &["session", "show", &id, "--json"]);
                if s["running_pid"].is_null() {
                    eprintln!("{verb} 뒤 턴: {}", s["turns"][0]);
                    break s["turns"][0]["outcome"].as_str().unwrap().to_string();
                }
                assert!(
                    Instant::now() < deadline,
                    "클라이언트가 끊긴 뒤에도 턴이 계속됩니다"
                );
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    };
    let outcome = outcome.as_str();
    match halt {
        Halt::Interrupt | Halt::ClientGone => {
            assert!(outcome.starts_with("aborted"), "{outcome}")
        }
        Halt::Stop => assert_eq!(outcome, "stopped"),
    }

    for (pid, exe, h) in &watched {
        assert!(
            h.wait(Duration::ZERO).unwrap(),
            "{verb} 뒤에도 {exe}({pid})가 살아 있습니다"
        );
    }
    let gone: Vec<u32> = watched.iter().map(|(p, _, _)| *p).collect();
    let table = process_table().unwrap();
    let orphans: Vec<_> = table
        .iter()
        .filter(|p| gone.contains(&p.parent_pid) || gone.contains(&p.pid))
        .collect();
    assert!(orphans.is_empty(), "남은 프로세스: {orphans:?}");
    eprintln!(
        "{verb} 뒤 확인: 살펴본 프로세스 {}개 모두 끝남, 그 아래 남은 프로세스 0개",
        watched.len()
    );

    let s = json(&data, &["session", "show", &id, "--json"]);
    assert!(s["running_pid"].is_null(), "{s}");
    assert_eq!(s["turns"][0]["outcome"], outcome);

    let rows = json(&data, &["log", "list", "--node", &id, "--json"]);
    assert_eq!(rows.as_array().unwrap().len(), 1, "{rows}");
    assert_eq!(rows[0]["outcome"], outcome);
    assert_eq!(rows[0]["is_error"], true);
}

#[test]
#[ignore = "모델(haiku)을 부른다. cargo test -p dndr --test session -- --ignored"]
fn 모델_중단하면_도구가_띄운_프로세스까지_남지_않는다() {
    halt_leaves_no_processes(Halt::Interrupt);
}

#[test]
#[ignore = "모델(haiku)을 부른다. cargo test -p dndr --test session -- --ignored"]
fn 모델_stop하면_도구가_띄운_프로세스까지_남지_않는다() {
    halt_leaves_no_processes(Halt::Stop);
}

#[test]
#[ignore = "모델(haiku)을 부른다. cargo test -p dndr --test session -- --ignored"]
fn 모델_send한_클라이언트가_끊기면_턴을_중단하고_프로세스도_남지_않는다() {
    halt_leaves_no_processes(Halt::ClientGone);
}

fn direct(data: &Path, req: &dendra_core::proto::Request) -> dendra_core::proto::Response {
    use dendra_core::paths;
    let pipe = paths::pipe_name(&paths::canonical_data_dir(data).unwrap());
    dendra_core::ipc::request(&pipe, req).expect("데몬 요청")
}

fn first_end_uuid(r: &Value) -> String {
    r["assistant_uuids"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
#[ignore = "모델(haiku)을 부른다. cargo test -p dndr --test session -- --ignored"]
fn 모델_fork_뒤_부모가_응답_없이_중단된_턴은_자식에_새지_않는다() {
    use dendra_core::proto::{Request, Response};

    let (_root, data, cwd) = setup("fork 누출");
    let _d = start(&data);
    let parent = node_with_session(&data, &cwd, "부모 카드");
    let pid: i64 = parent.parse().unwrap();

    let r = send(
        &data,
        &parent,
        NO_TOOLS,
        "기억할 단어는 '사과'다. '알겠다'라고만 답해.",
    );
    let point = first_end_uuid(&r);
    let child = ok(&data, &["session", "fork", &parent, "--title", "자식 카드"])
        .trim()
        .to_string();

    let mut sender = dndr_cmd(
        &data,
        &[
            "session",
            "send",
            &parent,
            "--model",
            "haiku",
            "--tools",
            "",
            "--json",
            "두 번째 단어 '사자'도 기억해. '알겠다'라고만 답해.",
        ],
    )
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        assert!(
            sender.try_wait().unwrap().is_none(),
            "중단하기 전에 부모의 턴이 끝났습니다"
        );
        if let Response::Session { info } = direct(&data, &Request::SessionShow { node_id: pid })
            && info.turns.iter().any(|t| t.ended_at.is_none())
        {
            match direct(&data, &Request::SessionInterrupt { node_id: pid }) {
                Response::Ok => break,
                other => panic!("중단 실패: {other:?}"),
            }
        }
        assert!(Instant::now() < deadline, "부모의 턴이 시작되지 않았습니다");
        std::thread::sleep(Duration::from_millis(5));
    }
    let out = sender.wait_with_output().unwrap();
    let r: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|_| {
        panic!("send 출력: {}", String::from_utf8_lossy(&out.stderr));
    });
    eprintln!("부모의 중단된 턴: {r}");
    assert!(r["outcome"].as_str().unwrap().starts_with("aborted"), "{r}");
    assert_eq!(r["assistant_uuids"].as_array().unwrap().len(), 0, "{r}");

    let c = json(&data, &["session", "show", &child, "--json"]);
    assert_eq!(c["node"]["fork_point"], point.as_str());
    let r = send(&data, &child, NO_TOOLS, LIST);
    let t = r["text"].as_str().unwrap();
    assert!(t.contains("사과") && !t.contains("사자"), "자식: {t}");
}

#[test]
#[ignore = "모델(haiku)을 부른다. cargo test -p dndr --test session -- --ignored"]
fn 모델_부모가_진행하지_않은_fork도_지점에_고정해_만든다() {
    let (_root, data, cwd) = setup("fork 고정");
    let _d = start(&data);
    let parent = node_with_session(&data, &cwd, "부모 카드");
    let r = send(
        &data,
        &parent,
        NO_TOOLS,
        "기억할 단어는 '사과'다. '알겠다'라고만 답해.",
    );
    let point = first_end_uuid(&r);
    let child = ok(&data, &["session", "fork", &parent, "--title", "자식 카드"])
        .trim()
        .to_string();
    let c = json(&data, &["session", "show", &child, "--json"]);
    assert_eq!(c["node"]["fork_point"], point.as_str());
    let r = send(&data, &child, NO_TOOLS, LIST);
    let t = r["text"].as_str().unwrap();
    assert!(t.contains("사과"), "자식: {t}");
    assert_eq!(r["session_id"], c["node"]["native_session_id"]);
    let p = json(&data, &["session", "show", &parent, "--json"]);
    assert_eq!(p["turns"].as_array().unwrap().len(), 1);
}

#[cfg(unix)]
#[test]
fn 보통_턴이_끝나면_setsid로_나간_하위_프로세스도_남지_않는다() {
    use std::os::unix::fs::PermissionsExt;

    let (root, data, cwd) = setup("보통 턴 정리");
    let pids = root.0.join("pid 목록");
    std::fs::write(&pids, "").unwrap();
    let linux = cfg!(target_os = "linux");
    let (detach, expect) = if linux { ("setsid ", 5) } else { ("", 3) };
    let other = root.0.join("다른 데이터");
    let rc = root.0.join("턴 안 dndr 종료 코드");
    let autostart = "\"$DENDRA_TEST_DNDR\" --data-dir \"$DENDRA_TEST_OTHER\" node list >/dev/null 2>&1\n\
                     echo $? > \"$DENDRA_TEST_RC\"\n";
    let third = if linux {
        "sh -c 'setsid sh -c \"sleep 303 & echo \\$! >> \\\"\\$0\\\"; echo \\$\\$ >> \\\"\\$0\\\"; wait\" \"$0\" </dev/null >/dev/null 2>&1 &' \"$f\"\n"
    } else {
        ""
    };
    let fake = root.0.join("가짜 claude");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\n\
             sid=''\n\
             while [ $# -gt 0 ]; do\n\
               case \"$1\" in\n\
                 --session-id|--resume) sid=\"$2\"; shift 2 ;;\n\
                 *) shift ;;\n\
               esac\n\
             done\n\
             f=\"$DENDRA_TEST_PIDS\"\n\
             sleep 301 </dev/null >/dev/null 2>&1 &\n\
             echo $! >> \"$f\"\n\
             {detach}sh -c 'sleep 302 & echo $! >> \"$0\"; echo $$ >> \"$0\"; wait' \"$f\" </dev/null >/dev/null 2>&1 &\n\
             {third}\
             {autostart}\
             while [ \"$(wc -l < \"$f\")\" -lt {expect} ]; do sleep 0.05; done\n\
             printf '{{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"%s\"}}\\n' \"$sid\"\n\
             read -r line\n\
             printf '{{\"type\":\"result\",\"subtype\":\"success\",\"terminal_reason\":\"completed\",\"is_error\":false,\"result\":\"ok\",\"session_id\":\"%s\"}}\\n' \"$sid\"\n\
             cat >/dev/null\n"
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

    let _d = Daemon(
        Command::new(env!("CARGO_BIN_EXE_dndr"))
            .envs([KO])
            .arg("--data-dir")
            .arg(&data)
            .args(["daemon", "run"])
            .env(dendra_core::adapter::claude::ENV_EXE, &fake)
            .env("CLAUDE_CONFIG_DIR", root.0.join("claude 설정"))
            .env("DENDRA_TEST_PIDS", &pids)
            .env("DENDRA_TEST_DNDR", env!("CARGO_BIN_EXE_dndr"))
            .env("DENDRA_TEST_OTHER", &other)
            .env("DENDRA_TEST_RC", &rc)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("dndr daemon run 실행"),
        data.clone(),
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    while !dndr(&data, &["status"]).status.success() {
        assert!(Instant::now() < deadline, "데몬이 준비되지 않았습니다");
        std::thread::sleep(Duration::from_millis(50));
    }
    let id = node_with_session(&data, &cwd, "정리 카드");
    let r = json(
        &data,
        &["session", "send", &id, "--model", "haiku", "--json", "안녕"],
    );
    assert_eq!(r["outcome"], "completed", "{r}");

    let ids: Vec<u32> = std::fs::read_to_string(&pids)
        .unwrap()
        .lines()
        .filter_map(|l| l.trim().parse().ok())
        .collect();
    assert_eq!(ids.len(), expect, "{ids:?}");
    let table = dendra_core::proc::process_table().unwrap();
    let left: Vec<_> = table.iter().filter(|p| ids.contains(&p.pid)).collect();
    assert!(left.is_empty(), "남은 프로세스: {left:?}");

    let code = std::fs::read_to_string(&rc).unwrap();
    let alive = dndr(&other, &["status"]).status.success();
    if alive {
        let _ = dndr(&other, &["daemon", "stop"]);
    }
    assert_eq!(code.trim(), "3", "턴 안 dndr의 종료 코드");
    assert!(!alive, "턴 안에서 데몬을 띄웠다");
    assert!(
        !other.join("daemon.log").exists(),
        "턴 안에서 데몬을 띄우려 했다"
    );
}
