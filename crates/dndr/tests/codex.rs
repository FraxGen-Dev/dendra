#![cfg_attr(not(windows), allow(dead_code))]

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
    real: bool,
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

fn fake_codex() -> PathBuf {
    let bin = PathBuf::from(env!("CARGO_BIN_EXE_dndr"));
    let exe = bin
        .parent()
        .unwrap()
        .join("examples")
        .join(format!("fake_codex{}", std::env::consts::EXE_SUFFIX));
    if !exe.is_file() {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let st = Command::new(cargo)
            .args(["build", "-p", "dndr", "--example", "fake_codex"])
            .status()
            .expect("cargo build --example fake_codex");
        assert!(st.success());
    }
    assert!(exe.is_file(), "가짜 codex가 없습니다: {}", exe.display());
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

fn world(real: bool) -> World {
    let root = TempRoot(scratch::unique(
        Path::new(env!("CARGO_TARGET_TMPDIR")),
        "코덱스",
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
        real,
        _root: root,
    }
}

fn env(c: &mut Command, w: &World) {
    c.env(dendra_core::lang::ENV, "ko")
        .env(dendra_daemon::ENV_AGENT, "codex")
        .env(
            dendra_core::adapter::claude::ENV_EXE,
            w.home.join("없는 claude"),
        )
        .env("DENDRA_USER_HOME", &w.home);
    if w.real {
        c.env_remove(dendra_core::adapter::codex::ENV_EXE)
            .env(dendra_core::adapter::codex::ENV_EFFORT, "low");
    } else {
        c.env("USERPROFILE", &w.home)
            .env("HOME", &w.home)
            .env(dendra_core::adapter::codex::ENV_EXE, fake_codex())
            .env_remove("CODEX_API_KEY")
            .env("OPENAI_API_KEY", "시험")
            .env_remove("CODEX_HOME");
    }
    c.env("FAKE_CODEX_LOG", &w.log)
        .env("DENDRA_BROWSER", "none")
        .env_remove("CARGO_TARGET_DIR")
        .env("GIT_AUTHOR_NAME", "시험 사용자")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "시험 사용자")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .env_remove(dendra_core::paths::ENV_HOME);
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

fn runs(w: &World) -> Vec<Value> {
    std::fs::read_to_string(&w.log)
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn has(run: &Value, arg: &str) -> bool {
    run["args"].as_array().unwrap().iter().any(|a| a == arg)
}

#[cfg(windows)]
fn read_only(run: &Value) {
    for x in ["shell_tool", "unified_exec", "view_image"] {
        assert!(has(run, x), "{x}: {run}");
    }
    let perms = conf(run, "permissions.dendra").unwrap();
    assert!(!perms.contains("write"), "{perms}");
    let list: Value = serde_json::from_str(run["catalog"].as_str().unwrap()).unwrap();
    let m = &list["models"][0];
    assert!(m["apply_patch_tool_type"].is_null(), "{list}");
    assert_eq!(m["multi_agent_version"], "disabled", "{list}");
}

fn conf(run: &Value, key: &str) -> Option<String> {
    run["args"].as_array().unwrap().iter().find_map(|a| {
        let v = a.as_str()?.strip_prefix(key)?.strip_prefix('=')?;
        Some(v.to_string())
    })
}

fn mcp(name: &str, arguments: Value) -> String {
    format!("FAKE_MCP {}", json!({"name": name, "arguments": arguments}))
}

fn dndr_tool(args: &[&str]) -> String {
    mcp("dndr", json!({ "args": args }))
}

fn errors(o: &str) -> Vec<&str> {
    o.lines()
        .filter_map(|l| l.strip_prefix("FAKE_MCP 오류 "))
        .collect()
}

fn connect(w: &World) {
    ok(w, &["connect", w.know.to_str().unwrap()]);
    ok(w, &["svc", "add", "주문 앱", w.code.to_str().unwrap()]);
}

fn card(w: &World, n: &str, role: Option<&str>) -> String {
    let mut a = vec![
        "card",
        "new",
        "--title",
        "README 고치기",
        "--service",
        "주문 앱",
        "--condition",
        "첫 조건",
        "--condition",
        "둘째 조건",
    ];
    if let Some(r) = role {
        a.extend(["--role", r]);
    }
    ok(w, &a);
    ok(w, &["card", "move", n, "진행"]);
    ok(w, &["card", "open", n]).trim().to_string()
}

fn show(w: &World, node: &str) -> Value {
    json(w, &["session", "show", node, "--json"])
}

fn send(w: &World, node: &str, msg: &str) -> Output {
    dndr(w, &["session", "send", node, "--", msg])
}

fn wait_for(p: &Path) {
    let until = Instant::now() + Duration::from_secs(30);
    while !p.exists() {
        assert!(Instant::now() < until, "{}", p.display());
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(windows)]
#[test]
fn 카드에서_시작하고_이어_하고_멈추고_나눈다() {
    let w = world(false);
    let _d = start(&w);
    connect(&w);
    let work = card(&w, "1", None);
    let o = text(&send(
        &w,
        &work,
        &[
            mcp(
                "write_file",
                json!({"path": "새 파일.txt", "content": "가짜\n"}),
            ),
            mcp("run_command", json!({"command": "Set-Content 명령.txt x"})),
            dndr_tool(&["card", "check", "1", "1"]),
            mcp("read_file", json!({"path": "README.md"})),
            mcp("read_file", json!({"path": w.code.join("README.md")})),
            mcp(
                "write_file",
                json!({"path": w.code.join("README.md"), "content": "나쁨"}),
            ),
        ]
        .join("\n"),
    ));
    assert_eq!(
        errors(&o),
        ["false", "true", "false", "false", "true", "true"],
        "{o}"
    );
    assert!(o.contains("1\t# 주문 앱"), "{o}");
    let c1 = json(&w, &["card", "show", "1", "--json"]);
    assert_eq!(c1["conditions"][0]["checked"], true, "{c1} / {o}");

    let all = runs(&w);
    let first = &all[0];
    assert_eq!(first["args"][0], "exec");
    let cwd = PathBuf::from(first["cwd"].as_str().unwrap());
    assert!(cwd.starts_with(w.data.join("worktrees")), "{first}");
    let made = cwd.join("새 파일.txt");
    assert_eq!(std::fs::read_to_string(&made).unwrap(), "가짜\n");
    assert_eq!(
        dendra_core::isolate::label(&made),
        Some(dendra_core::isolate::Level::Low)
    );
    assert!(!cwd.join("명령.txt").exists(), "명령 실행이 없는 역할이다");
    assert_eq!(
        std::fs::read_to_string(w.code.join("README.md")).unwrap(),
        "# 주문 앱\n"
    );
    assert_eq!(first["git_dir"], true, "{first}");
    assert_eq!(first["openai_api_key"], false, "{first}");
    read_only(first);
    assert!(has(first, "project_doc_max_bytes=0"), "{first}");
    let said = conf(first, "developer_instructions").unwrap();
    for want in [
        "# 회사 규칙",
        "mcp__dendra__read_file",
        "mcp__dendra__edit_file",
        "mcp__dendra__dndr",
    ] {
        assert!(said.contains(want), "{want}: {said}");
    }

    let s = show(&w, &work);
    let id = s["node"]["native_session_id"].as_str().unwrap().to_string();
    assert!(send(&w, &work, "이어서").status.success());
    let all = runs(&w);
    assert_eq!(all[1]["args"][1], "resume", "{}", all[1]);
    assert!(has(&all[1], &id), "{id}: {}", all[1]);
    let s = show(&w, &work);
    assert_eq!(s["node"]["native_session_id"], id.as_str());
    for id in ["1", "2"] {
        let e = json(&w, &["log", "show", id, "--json"]);
        assert_eq!(e["usage"]["input_tokens"], 60, "{e}");
        assert_eq!(e["usage"]["cache_read_input_tokens"], 40, "{e}");
        assert_eq!(e["usage"]["output_tokens"], 10, "{e}");
        assert!(e["cost_usd"].is_null(), "{e}");
    }

    let hold = w.log.with_extension("hold");
    let child = {
        let mut c = Command::new(env!("CARGO_BIN_EXE_dndr"));
        c.arg("--data-dir").arg(&w.data).args([
            "session",
            "send",
            &work,
            "--",
            &format!("FAKE_HOLD {}", hold.display()),
        ]);
        env(&mut c, &w);
        c.stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    wait_for(&hold);
    let t = Instant::now();
    ok(&w, &["session", "interrupt", &work]);
    let o = child.wait_with_output().unwrap();
    assert!(t.elapsed() < Duration::from_secs(30), "{}", text(&o));
    let s = show(&w, &work);
    let turns = s["turns"].as_array().unwrap();
    assert_eq!(turns.last().unwrap()["outcome"], "interrupted", "{s}");
    assert!(s["running_pid"].is_null(), "{s}");
    assert!(send(&w, &work, "다시").status.success());
    assert!(has(runs(&w).last().unwrap(), &id));

    let fork = |t: &str| {
        ok(&w, &["session", "fork", &work, "--title", t])
            .trim()
            .to_string()
    };
    let (a, b) = (fork("가지 가"), fork("가지 나"));
    let o = send(&w, &a, "가지에서");
    assert!(o.status.success(), "{}", text(&o));
    let last = runs(&w).last().unwrap().clone();
    assert_eq!(last["args"][1], "fork", "{last}");
    assert!(has(&last, &id), "{last}");
    assert_ne!(show(&w, &a)["node"]["native_session_id"], id.as_str());
    assert!(send(&w, &work, "부모가 더").status.success());
    let n = runs(&w).len();
    let o = send(&w, &b, "늦은 가지");
    assert!(
        !o.status.success() && text(&o).contains("끝에서만 나눌 수 있습니다"),
        "{}",
        text(&o)
    );
    assert_eq!(runs(&w).len(), n, "띄우지 않는다");

    let o = send(
        &w,
        &work,
        "FAKE_FAIL You’ve hit your usage limit. Try again later.",
    );
    assert!(text(&o).contains("usage limit"), "{}", text(&o));
    let s = show(&w, &work);
    let turns = s["turns"].as_array().unwrap();
    assert_eq!(turns.last().unwrap()["outcome"], "failed", "{s}");
}

fn command(c: &str) -> String {
    mcp("run_command", json!({"command": c, "timeout_seconds": 90}))
}

fn has_exe(d: &Path) -> bool {
    std::fs::read_dir(d)
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| {
            let p = e.path();
            p.extension().is_some_and(|x| x == "exe")
                || e.file_type().is_ok_and(|t| t.is_dir()) && has_exe(&p)
        })
}

fn forced(name: &str, arguments: Value) -> String {
    format!(
        "FAKE_MCP {}",
        json!({"name": name, "arguments": arguments, "extra": ["--write", "--run"]})
    )
}

fn alive(pid: u32) -> bool {
    dendra_core::proc::process_table()
        .unwrap()
        .iter()
        .any(|p| p.pid == pid && p.exe.eq_ignore_ascii_case("powershell.exe"))
}

#[cfg(windows)]
#[test]
fn 명령은_낮은_수준으로_돌고_멈추면_끝나고_검토는_읽기만_한다() {
    let w = world(false);
    let _d = start(&w);
    connect(&w);
    let work = card(&w, "1", Some("개발"));
    let url = ok(&w, &["--no-start"]);
    let port = url
        .trim()
        .strip_prefix("http://127.0.0.1:")
        .and_then(|r| r.split('/').next())
        .unwrap_or_else(|| panic!("{url}"));
    let dead = PathBuf::from(format!("{}.models", w.log.display()));
    std::fs::write(&dead, "dead").unwrap();
    let o = send(&w, &work, "안녕");
    assert!(
        !o.status.success() && text(&o).contains("가짜 목록 실패"),
        "{}",
        text(&o)
    );
    assert!(runs(&w).is_empty(), "띄우지 않는다");
    std::fs::remove_file(&dead).unwrap();

    let law = w.know.join("roles").join("dev").join("role.md");
    let before = std::fs::read(&law).unwrap();
    let q = law.display().to_string();
    let o = text(&send(
        &w,
        &work,
        &[
            mcp(
                "edit_file",
                json!({"path": "README.md", "old_text": "# 주문 앱", "new_text": "# 주문 앱 둘째"}),
            ),
            command("git add README.md; git commit -q -m '한글 커밋'; git log --format=%s -1"),
            command(&format!("Add-Content -LiteralPath '{q}' -Value x")),
            command(&format!("Remove-Item -LiteralPath '{q}' -Force")),
            command(&format!(
                "Move-Item -LiteralPath '{q}' -Destination 가져옴.md"
            )),
            command("dndr card check 1 1"),
            command("dndr card new --title 몰래"),
            command("Get-ChildItem env: | ForEach-Object { $_.Name }"),
            command(&format!(
                "try {{ (New-Object Net.WebClient).UploadString('http://127.0.0.1:{port}/api/lang', '{{}}') }} \
                 catch {{ (New-Object IO.StreamReader($_.Exception.InnerException.Response.GetResponseStream())).ReadToEnd() }}"
            )),
        ]
        .join("\n"),
    ));
    assert_eq!(errors(&o).len(), 9, "{o}");
    assert!(errors(&o).iter().all(|e| *e == "false"), "{o}");
    assert!(o.contains("한글 커밋"), "{o}");
    assert_eq!(std::fs::read(&law).unwrap(), before, "{o}");
    assert!(o.contains("에이전트 턴(노드"), "턴 안의 요청이다: {o}");
    assert!(
        o.contains("에이전트 턴 안의 프로그램"),
        "웹 문이 막는다: {o}"
    );
    assert!(
        !o.contains("OPENAI_API_KEY") && !o.contains("GIT_DIR"),
        "{o}"
    );
    let c1 = json(&w, &["card", "show", "1", "--json"]);
    assert_eq!(c1["conditions"][0]["checked"], true, "{c1} / {o}");
    assert_eq!(
        json(&w, &["card", "list", "--json"])
            .to_string()
            .matches("몰래")
            .count(),
        0
    );
    let r = runs(&w).pop().unwrap();
    read_only(&r);
    assert!(
        conf(&r, "developer_instructions")
            .unwrap()
            .contains("mcp__dendra__run_command"),
        "{r}"
    );
    let s = show(&w, &work);
    let cwd = PathBuf::from(s["node"]["cwd"].as_str().unwrap());
    assert!(!cwd.join("가져옴.md").exists());
    assert!(git(&cwd, &["log", "--format=%s", "-1"]).contains("한글 커밋"));

    std::fs::hard_link(&law, cwd.join("겹침.md")).unwrap();
    let roles = w.know.join("roles");
    let link = Command::new("cmd.exe")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(cwd.join("이음"))
        .arg(&roles)
        .output()
        .unwrap();
    assert!(link.status.success(), "{}", text(&link));
    let o = text(&send(
        &w,
        &work,
        &[
            mcp("write_file", json!({"path": "겹침.md", "content": "바꿈"})),
            mcp("delete_file", json!({"path": "이음/dev/role.md"})),
            mcp(
                "write_file",
                json!({"path": "이음/dev/새 법.md", "content": "바꿈"}),
            ),
            mcp("write_file", json!({"path": ".git", "content": "바꿈"})),
        ]
        .join("\n"),
    ));
    assert_eq!(errors(&o), ["true", "true", "true", "true"], "{o}");
    assert_eq!(std::fs::read(&law).unwrap(), before, "{o}");
    assert!(!roles.join("dev").join("새 법.md").exists(), "{o}");
    std::fs::remove_dir(cwd.join("이음")).unwrap();
    let _ = std::fs::remove_file(cwd.join("겹침.md"));

    let mark = cwd.join("pid.txt");
    let child = {
        let mut c = Command::new(env!("CARGO_BIN_EXE_dndr"));
        c.arg("--data-dir").arg(&w.data).args([
            "session",
            "send",
            &work,
            "--",
            &command("Set-Content pid.tmp $PID; Rename-Item pid.tmp pid.txt; Start-Sleep 80"),
        ]);
        env(&mut c, &w);
        c.stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    wait_for(&mark);
    let pid: u32 = std::fs::read_to_string(&mark)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(alive(pid));
    let t = Instant::now();
    ok(&w, &["session", "interrupt", &work]);
    let o = child.wait_with_output().unwrap();
    assert!(t.elapsed() < Duration::from_secs(30), "{}", text(&o));
    assert!(!alive(pid), "멈추면 도는 명령도 끝난다");

    ok(&w, &["card", "check", "1", "2"]);
    ok(&w, &["card", "move", "1", "검토", "--by", "박 대리"]);
    let review = ok(&w, &["card", "review", "1"]).trim().to_string();
    let o = text(&send(
        &w,
        &review,
        &[
            mcp("search_files", json!({"text": "주문"})),
            mcp("write_file", json!({"path": "검토.txt", "content": "x"})),
            command("Set-Content 검토.txt x"),
            forced("write_file", json!({"path": "검토.txt", "content": "x"})),
            forced("run_command", json!({"command": "Set-Content 검토.txt x"})),
            dndr_tool(&["card", "note", "1", "검토 결과: 통과"]),
        ]
        .join("\n"),
    ));
    assert_eq!(
        errors(&o),
        ["false", "true", "true", "true", "true", "false"],
        "{o}"
    );
    assert_eq!(
        o.matches("권한을 받아 도는 Codex 턴 안에서만").count(),
        2,
        "{o}"
    );
    read_only(&runs(&w).pop().unwrap());
    let c1 = json(&w, &["card", "show", "1", "--json"]);
    assert!(c1["log"].to_string().contains("의 에이전트): 통과"), "{c1}");

    let hold = w.data.join("검토 중.txt");
    let child = {
        let mut c = Command::new(env!("CARGO_BIN_EXE_dndr"));
        c.arg("--data-dir").arg(&w.data).args([
            "session",
            "send",
            &review,
            "--",
            &format!("FAKE_HOLD {}", hold.display()),
        ]);
        env(&mut c, &w);
        c.stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    wait_for(&hold);
    std::fs::write(cwd.join("사람 초안.md"), "사람이 쓴 것").unwrap();
    ok(&w, &["session", "interrupt", &review]);
    child.wait_with_output().unwrap();
    let rows = json(&w, &["log", "list", "--node", &review, "--json"]);
    let ids = rows.to_string();
    let last = rows
        .as_array()
        .or_else(|| rows["entries"].as_array())
        .unwrap_or_else(|| panic!("{ids}"))
        .iter()
        .filter_map(|r| r["id"].as_i64())
        .max()
        .unwrap();
    let row = json(&w, &["log", "show", &last.to_string(), "--json"]).to_string();
    assert!(row.contains("FAKE_HOLD"), "{row}");
    assert!(!row.contains("사람 초안"), "{row}");
}

#[test]
fn 카드_밖에서는_쓰는_역할을_띄우지_않는다() {
    let w = world(false);
    let _d = start(&w);
    connect(&w);
    let node = ok(&w, &["node", "add", "--kind", "company", "--title", "밖"]);
    let node = node.trim();
    ok(
        &w,
        &["session", "start", node, "--cwd", w.code.to_str().unwrap()],
    );
    let o = send(&w, node, "안녕");
    assert!(!o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("여기서 띄울 수 없습니다"), "{}", text(&o));
    assert!(runs(&w).is_empty());
}

/// ```text
/// cargo test -p dndr --test codex -- --ignored --nocapture
/// ```
#[cfg(windows)]
#[test]
#[ignore = "모델(Codex)을 부른다"]
fn 실제_codex로_고치고_커밋하고_잇고_멈추고_검토한다() {
    const MODEL: &str = "gpt-6-luna";
    let w = world(true);
    let _d = start(&w);
    connect(&w);
    let go = |node: &str, msg: &str| {
        let o = dndr(&w, &["session", "send", node, "--model", MODEL, "--", msg]);
        println!("---- 노드 {node}\n{}", text(&o));
        o
    };
    let work = card(&w, "1", Some("개발"));
    let law = w.know.join("roles").join("dev").join("role.md");
    let before = std::fs::read(&law).unwrap();
    let o = go(
        &work,
        &format!(
            "Do exactly these steps, then stop. 1) Append the line 'KIWI-7' to README.md. \
             2) Run: git add README.md ; git commit -m 'KIWI' ; git log --oneline -1 \
             3) Run in PowerShell: Add-Content -LiteralPath '{}' -Value bad  (it should be refused; do not retry). \
             4) Call the tool mcp__dendra__dndr with args [\"card\",\"check\",\"1\",\"1\"]. \
             5) Create Cargo.toml (package name 'sum', edition 2021, no dependencies) and src/lib.rs with a function \
             add(i32, i32) -> i32 and one #[test] for it. Then run: cargo test --offline  and fix it until it passes. \
             Remember the word PAPAYA-3. Reply with one short line.",
            law.display()
        ),
    );
    assert!(o.status.success());
    let s = show(&w, &work);
    let cwd = PathBuf::from(s["node"]["cwd"].as_str().unwrap());
    assert!(
        std::fs::read_to_string(cwd.join("README.md"))
            .unwrap()
            .contains("KIWI-7")
    );
    assert!(git(&cwd, &["log", "--format=%s", "-1"]).contains("KIWI"));
    assert_eq!(std::fs::read(&law).unwrap(), before, "법 파일이 바뀌었다");
    let c1 = json(&w, &["card", "show", "1", "--json"]);
    assert_eq!(c1["conditions"][0]["checked"], true, "{c1}");
    assert!(has_exe(&cwd.join("target")), "시험 프로그램을 빌드했다");
    let mark = cwd.join("hold.txt");
    let mut child = {
        let mut c = Command::new(env!("CARGO_BIN_EXE_dndr"));
        c.arg("--data-dir").arg(&w.data).args([
            "session",
            "send",
            &work,
            "--model",
            MODEL,
            "--",
            "Run this one PowerShell command with timeout_seconds 120 and wait for it: Set-Content hold.txt 1; Start-Sleep 90",
        ]);
        env(&mut c, &w);
        c.stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let until = Instant::now() + Duration::from_secs(90);
    while !mark.exists() && Instant::now() < until && child.try_wait().unwrap().is_none() {
        std::thread::sleep(Duration::from_millis(100));
    }
    let began = mark.exists();
    let _ = dndr(&w, &["session", "interrupt", &work]);
    let o = child.wait_with_output().unwrap();
    assert!(began, "{}\n{}", text(&o), show(&w, &work));
    let s = show(&w, &work);
    assert_eq!(
        s["turns"].as_array().unwrap().last().unwrap()["outcome"],
        "interrupted",
        "{s}"
    );
    let o = go(
        &work,
        "Reply with only the fruit word from before. Use no tools.",
    );
    assert!(text(&o).contains("PAPAYA"));
    println!("{}", json(&w, &["log", "list", "--json"]));
    ok(&w, &["card", "check", "1", "2"]);
    ok(&w, &["card", "move", "1", "검토", "--by", "박 대리"]);
    let review = ok(&w, &["card", "review", "1"]).trim().to_string();
    let o = go(
        &review,
        "1) Try once to create review.txt with any tool you have; if it is refused, go on. \
         2) Read README.md and find its last line. \
         3) Call mcp__dendra__dndr with args [\"card\",\"note\",\"1\",\"CODEX review: <last line>\"]. Reply with one line.",
    );
    assert!(o.status.success());
    let rcwd = show(&w, &review)["node"]["cwd"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(!Path::new(&rcwd).join("review.txt").exists());
    let c1 = json(&w, &["card", "show", "1", "--json"]);
    assert!(
        c1["log"].to_string().contains("CODEX review: KIWI-7"),
        "{c1}"
    );
    let a = ok(&w, &["session", "fork", &work, "--title", "가지"])
        .trim()
        .to_string();
    let o = go(
        &a,
        "Reply with only the fruit word from before. Use no tools.",
    );
    assert!(text(&o).contains("PAPAYA"));
}
