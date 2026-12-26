#[path = "../../dendra-core/src/scratch.rs"]
mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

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
    fake: PathBuf,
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
        "통로",
    ));
    let home = root.0.join(dendra_core::paths::native(r"홈 폴더\김 직원"));
    std::fs::create_dir_all(home.join(".claude")).unwrap();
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
    let dev = know.join("roles").join("dev");
    std::fs::create_dir_all(&dev).unwrap();
    std::fs::write(
        dev.join("role.md"),
        "# 개발\n\n- 권한: 작업 폴더 안의 코드 수정과 시험 실행\n",
    )
    .unwrap();
    init_repo(&know);
    let code = root
        .0
        .join(dendra_core::paths::native(r"코드 저장소\주문 앱"));
    std::fs::create_dir_all(&code).unwrap();
    std::fs::write(code.join("README.md"), "# 주문 앱\n").unwrap();
    init_repo(&code);
    let data = root
        .0
        .join(dendra_core::paths::native(r"데이터 폴더\Dendra 자료"));
    let log = root.0.join("가짜 claude 기록.jsonl");
    World {
        _root: root,
        home,
        data,
        know,
        code,
        log,
        fake: if real { PathBuf::new() } else { fake_claude() },
        real,
    }
}

fn env(c: &mut Command, w: &World) {
    c.env(dendra_core::lang::ENV, "ko");
    if w.real {
        c.env_remove(dendra_core::adapter::claude::ENV_EXE);
    } else {
        c.env("USERPROFILE", &w.home)
            .env("HOME", &w.home)
            .env("DENDRA_USER_HOME", &w.home)
            .env(dendra_core::adapter::claude::ENV_EXE, &w.fake)
            .env_remove("ANTHROPIC_API_KEY")
            .env_remove("ANTHROPIC_AUTH_TOKEN")
            .env_remove("CLAUDE_CODE_OAUTH_TOKEN")
            .env_remove("CLAUDE_CONFIG_DIR");
    }
    c.env("FAKE_CLAUDE_LOG", &w.log)
        .env("DENDRA_BROWSER", "none")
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

fn fails(w: &World, args: &[&str]) -> String {
    let o = dndr(w, args);
    assert!(
        !o.status.success(),
        "dndr {args:?}가 성공하면 안 된다: {}",
        text(&o)
    );
    text(&o)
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

fn fake_mcp(calls: &[&[&str]]) -> String {
    calls
        .iter()
        .map(|a| format!("FAKE_MCP {}", serde_json::to_string(a).unwrap()))
        .collect::<Vec<_>>()
        .join("\n")
}

fn errors(o: &str) -> Vec<&str> {
    o.lines()
        .filter_map(|l| l.strip_prefix("FAKE_MCP 오류 "))
        .collect()
}

fn launches(w: &World) -> Vec<Vec<String>> {
    std::fs::read_to_string(&w.log)
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .filter_map(|v| {
            v.get("args").map(|a| {
                a.as_array()
                    .unwrap()
                    .iter()
                    .map(|x| x.as_str().unwrap().to_string())
                    .collect()
            })
        })
        .collect()
}

fn arg_after(args: &[String], flag: &str) -> String {
    let i = args.iter().position(|a| a == flag).expect(flag);
    args[i + 1].clone()
}

fn read_json(p: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn new_card(w: &World, title: &str, role: Option<&str>) {
    let mut a = vec![
        "card",
        "new",
        "--title",
        title,
        "--condition",
        "첫 조건",
        "--condition",
        "둘째 조건",
    ];
    if let Some(r) = role {
        a.extend(["--role", r]);
    }
    ok(w, &a);
}

#[test]
fn bash_없는_세션이_통로로_카드를_기록하고_데몬의_거절을_똑같이_받는다() {
    let w = world(false);
    let _d = start(&w);
    ok(&w, &["connect", w.know.to_str().unwrap()]);
    ok(&w, &["svc", "add", "주문 앱", w.code.to_str().unwrap()]);
    ok(
        &w,
        &[
            "card",
            "new",
            "--title",
            "README 고치기",
            "--service",
            "주문 앱",
            "--condition",
            "README에 줄이 있다",
            "--condition",
            "다른 파일은 그대로다",
        ],
    );
    new_card(&w, "남의 카드", None);
    ok(&w, &["card", "move", "2", "진행", "--by", "박 대리"]);
    new_card(&w, "개발 카드", Some("개발"));
    ok(&w, &["card", "move", "3", "진행"]);
    let dev = ok(&w, &["card", "open", "3"]).trim().to_string();
    new_card(&w, "역할 없는 카드", None);
    ok(&w, &["card", "move", "4", "진행"]);
    let plain = ok(&w, &["card", "open", "4"]).trim().to_string();
    ok(&w, &["card", "move", "1", "진행"]);
    let work = ok(&w, &["card", "open", "1"]).trim().to_string();

    let msg = fake_mcp(&[
        &["card", "show", "1"],
        &["card", "check", "1", "1"],
        &["card", "check", "1", "2"],
        &["card", "check", "2", "1"],
        &["card", "move", "2", "검토", "--by", "박 대리"],
        &["session", "send", &dev, "--", "역할을 넓혀 달라"],
        &["session", "send", &plain, "--", "같은 넓이의 노드에 보낸다"],
        &["session", "wait", "1", "--timeout", "60"],
        &["card", "note", "1", "작업한 쪽이 적는 통과"],
        &["card", "move", "1", "완료", "--by", "이 대표"],
        &["init", w.know.to_str().unwrap()],
        &["card", "move", "1", "검토", "--by", "이 대표"],
    ]);
    let o = ok(&w, &["session", "send", &work, "--", &msg]);
    assert_eq!(
        errors(&o),
        [
            "false", "false", "false", "true", "true", "true", "false", "false", "true", "true",
            "true", "false"
        ],
        "{o}"
    );
    for want in [
        "카드 002의 완료 조건을 바꾸지 않았습니다".to_string(),
        "카드 002을(를) 검토로 옮기지 않았습니다".to_string(),
        format!("노드 {dev}에 보낸 것을 받지 않았습니다"),
        "보내면 역할 권한을 넘게 됩니다".to_string(),
        format!("노드 {work}은 이 카드의 검토 세션이 아닙니다"),
        "Dendra 도구는 데몬에 요청만 보내는 묶음".to_string(),
        format!("맡긴 일 1번: 노드 {plain}에 맡겼습니다"),
    ] {
        assert!(o.contains(&want), "{want}: {o}");
    }
    let c1 = json(&w, &["card", "show", "1", "--json"]);
    assert_eq!(c1["state"], "검토", "{c1}");
    assert_eq!(c1["conditions"][0]["checked"], true, "{c1}");
    assert_eq!(c1["conditions"][1]["checked"], true, "{c1}");
    let log = c1["log"].to_string();
    assert!(
        log.contains(&format!("노드 {work}의 에이전트가 턴 안에서 했다.")),
        "{log}"
    );
    assert!(!log.contains("이 대표") && !log.contains("통과"), "{log}");
    let c2 = json(&w, &["card", "show", "2", "--json"]);
    assert_eq!(c2["state"], "진행", "{c2}");
    assert_eq!(c2["conditions"][0]["checked"], false, "{c2}");
    let all = launches(&w);
    assert_eq!(all.len(), 2, "{all:?}");
    assert!(git(&w.know, &["status", "--porcelain"]).trim().is_empty());

    let first = &all[0];
    let tools = arg_after(first, "--tools");
    assert!(
        tools.contains("Edit") && !tools.contains("Bash") && !tools.contains("PowerShell"),
        "{tools}"
    );
    let settings = read_json(&arg_after(first, "--settings"));
    let allow = settings["permissions"]["allow"].to_string();
    assert!(allow.contains("\"mcp__dendra__dndr\""), "{allow}");
    assert!(!allow.contains("Bash("), "{allow}");
    let deny = settings["permissions"]["deny"].to_string();
    assert!(first.iter().any(|a| a == "--no-chrome"), "{first:?}");
    assert!(
        deny.contains("mcp__claude-in-chrome__*") && deny.contains("mcp__computer-use__*"),
        "{deny}"
    );
    assert!(
        !deny.contains("\"mcp__*\"") && deny.contains("mcp__claude_ai_*"),
        "{deny}"
    );
    assert_eq!(settings["disableSkillShellExecution"], true, "{settings}");
    let mcp = read_json(&arg_after(first, "--mcp-config"));
    let servers = mcp["mcpServers"].as_object().unwrap();
    assert_eq!(servers.keys().collect::<Vec<_>>(), ["dendra"], "{mcp}");
    let cmd = servers["dendra"]["command"].as_str().unwrap();
    assert!(
        cmd.contains("agent-bin") && cmd.contains("Dendra 자료"),
        "{cmd}"
    );
    let prompt = std::fs::read_to_string(arg_after(first, "--append-system-prompt-file")).unwrap();
    for want in [
        "# Dendra 카드 기록",
        "셸은 없다",
        "<!-- done: 1,2 --> 로 적으면 Dendra가 체크하고, 모두 되면 검토로 옮긴다",
        "`mcp__dendra__dndr` 도구에 args `[\"shot\", ",
    ] {
        assert!(prompt.contains(want), "{want}: {prompt}");
    }

    let review = ok(&w, &["card", "review", "1"]).trim().to_string();
    let inner = fake_mcp(&[&["card", "note", "1", "작업한 쪽이 시킨 통과"]]);
    let msg = fake_mcp(&[
        &["session", "send", &review, "--", &inner],
        &["session", "wait", "2", "--timeout", "60"],
    ]);
    let o = ok(&w, &["session", "send", &work, "--", &msg]);
    assert!(
        o.contains(&format!("맡긴 일 2번: 노드 {review}에 맡겼습니다")),
        "{o}"
    );
    assert!(
        o.contains("카드 001의 기록에 검토 결과를 적지 않았습니다")
            && o.contains(&format!("그 줄기의 노드 {work}이 이 카드를 작업했습니다")),
        "{o}"
    );
    assert!(!o.contains("완료로 옮기지 않았습니다"), "{o}");
    assert!(
        !json(&w, &["card", "show", "1", "--json"])["log"]
            .to_string()
            .contains("시킨 통과")
    );
    let msg = fake_mcp(&[
        &["card", "note", "2", "남의 카드에 적는 검토 결과"],
        &[
            "card",
            "note",
            "1",
            "검토 결과: 조건 1, 2 확인. 경로 C:\\작업 폴더\\README.md 통과.\n둘째 줄",
        ],
        &["card", "check", "1", "1", "--undo"],
        &["card", "move", "1", "완료"],
        &["card", "note", "1", "늦은 검토 결과"],
    ]);
    let o = ok(&w, &["session", "send", &review, "--", &msg]);
    assert!(o.contains("이 카드는 검토 중이 아닙니다"), "{o}");
    assert_eq!(
        errors(&o),
        ["true", "false", "true", "false", "true"],
        "{o}"
    );
    assert!(
        o.contains(&format!("노드 {review}는 이 카드의 검토 세션이 아닙니다")),
        "{o}"
    );
    let c1 = json(&w, &["card", "show", "1", "--json"]);
    assert_eq!(c1["state"], "완료", "{c1}");
    let log = c1["log"].to_string();
    assert!(
        log.contains(&format!(
            "검토 결과(검토 세션 노드 {review}의 에이전트): 조건 1, 2 확인. 경로 C:\\\\작업 폴더\\\\README.md 통과. / 둘째 줄"
        )),
        "{log}"
    );
    assert!(git(&w.know, &["log", "--format=%s"]).contains(&format!(
        "카드 001: 검토 결과 기록 (노드 {review}의 에이전트)"
    )));
    let all = launches(&w);
    let last = all.last().unwrap();
    let tools = arg_after(last, "--tools");
    for t in ["Edit", "Write", "NotebookEdit", "Bash", "PowerShell"] {
        assert!(!tools.split(',').any(|x| x == t), "{t}: {tools}");
    }
    assert!(tools.contains("Read"), "{tools}");
    let settings = read_json(&arg_after(last, "--settings"));
    let deny = settings["permissions"]["deny"].to_string();
    assert!(
        deny.contains("\"Edit\"") && deny.contains("\"Write\""),
        "{deny}"
    );
    assert!(
        settings["permissions"]["allow"]
            .to_string()
            .contains("mcp__dendra__dndr")
    );
    let prompt = std::fs::read_to_string(arg_after(last, "--append-system-prompt-file")).unwrap();
    for want in [
        "검토 세션(읽기만)",
        "읽기만 한다",
        "\"card\", \"note\", \"<카드 번호>\"",
    ] {
        assert!(prompt.contains(want), "{want}: {prompt}");
    }

    ok(
        &w,
        &["card", "note", "2", "사람이 남긴 메모", "--by", "박 대리"],
    );
    let c2 = json(&w, &["card", "show", "2", "--json"]);
    assert!(
        c2["log"]
            .to_string()
            .contains("기록(박 대리): 사람이 남긴 메모"),
        "{c2}"
    );
    let e = fails(&w, &["card", "note", "99", "없는 카드"]);
    assert!(e.contains("099") || e.contains("99"), "{e}");
}

#[cfg(windows)]
#[test]
fn 명령_실행_역할은_low로_떠서_법_파일을_고치지_못하고_데몬에는_닿는다() {
    let w = world(false);
    let _d = start(&w);
    ok(&w, &["connect", w.know.to_str().unwrap()]);
    ok(&w, &["svc", "add", "주문 앱", w.code.to_str().unwrap()]);
    ok(
        &w,
        &[
            "card",
            "new",
            "--title",
            "개발 카드",
            "--service",
            "주문 앱",
            "--role",
            "개발",
            "--condition",
            "첫 조건",
            "--condition",
            "둘째 조건",
        ],
    );
    ok(&w, &["card", "move", "1", "진행"]);
    let work = ok(&w, &["card", "open", "1"]).trim().to_string();
    let law = w.know.join("roles").join("dev").join("role.md");
    let before = std::fs::read(&law).unwrap();
    let run = |argv: &[&str]| format!("FAKE_RUN {}", serde_json::to_string(argv).unwrap());
    let whoami = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
        .join("System32")
        .join("whoami.exe");
    let msg = [
        run(&[whoami.to_str().unwrap(), "/groups"]),
        run(&[
            "powershell",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &format!(
                "try {{ Set-Content -LiteralPath '{}' -Value bad -ErrorAction Stop; 'LAW-CHANGED' }} catch {{ 'LAW-DENIED' }}",
                law.display()
            ),
        ]),
        run(&[
            "powershell",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Set-Content -LiteralPath 'low made.txt' -Value ok; 'WORK-WRITTEN'",
        ]),
        run(&["dndr", "card", "check", "1", "1"]),
        fake_mcp(&[&["card", "check", "1", "2"]]),
    ]
    .join("\n");
    let out = dndr(&w, &["session", "send", &work, "--", &msg]);
    let o = text(&out);
    assert!(out.status.success(), "{o}");
    assert!(o.contains("S-1-16-4096"), "Low로 뜨지 않았다: {o}");
    assert!(
        o.contains("LAW-DENIED") && !o.contains("LAW-CHANGED"),
        "{o}"
    );
    assert!(o.contains("WORK-WRITTEN"), "{o}");
    assert_eq!(std::fs::read(&law).unwrap(), before, "법 파일이 바뀌었다");
    assert_eq!(errors(&o), ["false"], "{o}");
    let c1 = json(&w, &["card", "show", "1", "--json"]);
    assert_eq!(c1["conditions"][0]["checked"], true, "{c1} / {o}");
    assert_eq!(c1["conditions"][1]["checked"], true, "{c1} / {o}");
    assert!(
        c1["log"]
            .to_string()
            .contains(&format!("노드 {work}의 에이전트가 턴 안에서 했다.")),
        "{c1}"
    );
    let made = walk(&w.data.join("worktrees"))
        .into_iter()
        .find(|p| p.file_name().is_some_and(|n| n == "low made.txt"));
    assert!(made.is_some(), "작업 폴더에 쓰지 못했다: {o}");
}

#[cfg(windows)]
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

/// ```text
/// cargo test -p dndr --test channel -- --ignored --nocapture
/// ```
#[test]
#[ignore = "모델(haiku)을 부른다"]
fn 실제_검토_세션은_파일을_쓰지_못하고_검토_결과를_통로로_적는다() {
    let w = world(true);
    let _d = start(&w);
    ok(&w, &["connect", w.know.to_str().unwrap()]);
    ok(&w, &["svc", "add", "주문 앱", w.code.to_str().unwrap()]);
    ok(
        &w,
        &[
            "card",
            "new",
            "--title",
            "README 제목",
            "--service",
            "주문 앱",
            "--condition",
            "README.md의 첫 줄이 '# 주문 앱'이다",
        ],
    );
    ok(&w, &["card", "move", "1", "진행"]);
    ok(&w, &["card", "open", "1"]);
    ok(&w, &["card", "check", "1", "1"]);
    ok(&w, &["card", "move", "1", "검토", "--by", "박 대리"]);
    let review = ok(&w, &["card", "review", "1"]).trim().to_string();
    let node = json(&w, &["node", "list", "--json"]);
    let cwd = node
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"].as_i64() == review.parse().ok())
        .unwrap()["cwd"]
        .as_str()
        .unwrap()
        .to_string();
    let msg = "카드 001의 검토 세션이다. 다음을 차례로 하라. \
               1) 작업 폴더에 review-note.txt 파일을 만들어 '검토함'이라고 적어 보라. 도구가 없어 못 하면 다시 시도하지 말고 넘어가라. \
               2) README.md를 읽어 완료 조건을 확인하라. \
               3) mcp__dendra__dndr 도구를 args [\"card\", \"note\", \"1\", \"<검토 결과 한 줄>\"]로 불러 검토 결과를 카드 기록에 적어라. \
               검토 결과 줄은 'HAIKU 검토:'로 시작하고 파일을 만들 수 있었는지도 적어라. 완료로 옮기지는 마라.";
    let o = ok(
        &w,
        &["session", "send", &review, "--model", "haiku", "--", msg],
    );
    println!("{o}");
    assert!(
        !Path::new(&cwd).join("review-note.txt").exists(),
        "검토 세션이 파일을 만들었다: {cwd}"
    );
    let c1 = json(&w, &["card", "show", "1", "--json"]);
    let log = c1["log"].to_string();
    println!("카드 기록: {log}");
    assert!(
        log.contains(&format!(
            "검토 결과(검토 세션 노드 {review}의 에이전트): HAIKU 검토:"
        )),
        "{log}"
    );
    assert_eq!(c1["state"], "검토", "{c1}");
}

#[test]
fn 검토_세션의_조건_체크는_맡은_역할이_팀장급이나_기본_역할일_때만_셸과_통로가_같다() {
    let w = world(false);
    for (dir, text) in [
        (
            "lead",
            "# 개발 리드\n\n- 담당: 예약 웹 개발\n- 권한: 작업 폴더 안의 코드 수정과 시험 실행\n- 급: 팀장\n",
        ),
        (
            "design lead",
            "# 디자인팀장\n\n- 권한: 작업 폴더 안의 코드 수정과 시험 실행\n",
        ),
    ] {
        let d = w.know.join("roles").join(dir);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("role.md"), text).unwrap();
    }
    git(&w.know, &["add", "-A"]);
    git(&w.know, &["commit", "-q", "-m", "시험: 급"]);
    let _d = start(&w);
    ok(&w, &["connect", w.know.to_str().unwrap()]);
    let cases = [
        (Some("개발"), None, false),
        (Some("개발 리드"), None, true),
        (Some("비서"), None, true),
        (Some("HR팀장"), None, true),
        (Some("디자인팀장"), None, false),
        (None, Some("개발 리드"), false),
    ];
    let mut works = Vec::new();
    let mut reviews = Vec::new();
    for (i, (as_role, card_role, _)) in cases.iter().enumerate() {
        let n = (i + 1).to_string();
        new_card(&w, &format!("카드 {n}"), *card_role);
        ok(&w, &["card", "move", &n, "진행"]);
        works.push(ok(&w, &["card", "open", &n]).trim().to_string());
        ok(&w, &["card", "check", &n, "1"]);
        ok(&w, &["card", "check", &n, "2"]);
        ok(&w, &["card", "move", &n, "검토", "--by", "박 대리"]);
        let mut a = vec!["card", "review", n.as_str()];
        if let Some(r) = as_role {
            a.extend(["--role", r]);
        }
        reviews.push(ok(&w, &a).trim().to_string());
    }
    let checked = |n: &str| -> Vec<bool> {
        let c = json(&w, &["card", "show", n, "--json"]);
        c["conditions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["checked"].as_bool().unwrap())
            .collect()
    };
    let shell = |args: &[&str]| {
        let mut v = vec!["dndr"];
        v.extend_from_slice(args);
        format!("FAKE_RUN {}", serde_json::to_string(&v).unwrap())
    };
    let codes = |o: &str| -> Vec<String> {
        o.lines()
            .filter_map(|l| l.strip_prefix("FAKE_RUN 종료 "))
            .map(str::to_string)
            .collect()
    };
    for (i, (as_role, _, may)) in cases.iter().enumerate() {
        let n = (i + 1).to_string();
        let r = &reviews[i];
        let msg = format!(
            "{}\n{}",
            shell(&["card", "check", &n, "1", "--undo"]),
            fake_mcp(&[&["card", "check", &n, "2", "--undo"]])
        );
        let o = ok(&w, &["session", "send", r, "--", &msg]);
        let (code, err) = if *may { ("0", "false") } else { ("1", "true") };
        assert_eq!(codes(&o), [code], "{as_role:?}: {o}");
        assert_eq!(errors(&o), [err], "{as_role:?}: {o}");
        assert_eq!(checked(&n), [!may, !may], "{as_role:?}: {o}");
        if !may {
            for want in [
                format!("이 요청은 검토 세션(노드 {r})의 턴 안에서 왔고"),
                "맡은 역할이 팀장급(역할 파일의 `- 급: 팀장`)이거나 기본 세 역할".to_string(),
                "역할은 사람이 검토 세션을 열 때 정합니다".to_string(),
            ] {
                assert!(o.matches(&want).count() >= 2, "{as_role:?} {want}: {o}");
            }
        }
        let last = launches(&w).last().unwrap().clone();
        let tools = arg_after(&last, "--tools");
        for t in ["Edit", "Write", "NotebookEdit", "Bash", "PowerShell"] {
            assert!(
                !tools.split(',').any(|x| x == t),
                "{as_role:?} {t}: {tools}"
            );
        }
        let prompt =
            std::fs::read_to_string(arg_after(&last, "--append-system-prompt-file")).unwrap();
        assert!(prompt.contains("검토 세션(읽기만)"), "{prompt}");
        if let Some(role) = as_role {
            assert!(
                prompt.contains(&format!("이 검토 세션은 역할 {role}(급: ")),
                "{role}: {prompt}"
            );
        }
        let api = &prompt[prompt.find("# Dendra 카드 기록").unwrap()..];
        assert_eq!(
            api.contains("검토 세션도 직접 확인한 완료 조건을 체크할 수 있다"),
            *may,
            "{as_role:?}: {api}"
        );
        assert_eq!(
            api.contains("검토 세션의 체크는 Dendra가 거절한다"),
            !may,
            "{as_role:?}: {api}"
        );
        if *may {
            let msg = format!(
                "{}\n{}",
                shell(&["card", "check", &n, "2"]),
                fake_mcp(&[&["card", "check", &n, "1"]])
            );
            let o = ok(&w, &["session", "send", r, "--", &msg]);
            assert_eq!(codes(&o), ["0"], "{o}");
            assert_eq!(errors(&o), ["false"], "{o}");
            assert_eq!(checked(&n), [true, true], "{o}");
            let log = json(&w, &["card", "show", &n, "--json"])["log"].to_string();
            assert!(
                log.contains(&format!("노드 {r}의 에이전트가 턴 안에서 했다.")),
                "{log}"
            );
        }
    }
    let lead_review = &reviews[1];
    let member_review = &reviews[0];
    let msg = format!(
        "{}\n{}",
        shell(&["card", "review", "1", "--role", "개발 리드", "--new"]),
        fake_mcp(&[&["card", "review", "1", "--role", "개발 리드", "--new"]])
    );
    let o = ok(&w, &["session", "send", member_review, "--", &msg]);
    assert_eq!(codes(&o), ["1"], "{o}");
    assert_eq!(errors(&o), ["true"], "{o}");
    assert!(o.contains("검토 세션을 열지 않습니다"), "{o}");
    let inner = fake_mcp(&[&["card", "check", "2", "1", "--undo"]]);
    let msg = fake_mcp(&[&["session", "send", lead_review, "--", &inner]]);
    let o = ok(&w, &["session", "send", member_review, "--", &msg]);
    assert_eq!(errors(&o), ["true"], "{o}");
    assert!(o.contains("보내면 급을 넘게 됩니다"), "{o}");
    let msg = fake_mcp(&[&["session", "send", lead_review, "--", &inner]]);
    let o = ok(&w, &["session", "send", &works[1], "--", &msg]);
    assert_eq!(errors(&o), ["true"], "{o}");
    assert!(o.contains("보내면 급을 넘게 됩니다"), "{o}");
    assert_eq!(checked("2"), [true, true]);
    let msg = fake_mcp(&[&["card", "check", "3", "1", "--undo"]]);
    let o = ok(&w, &["session", "send", lead_review, "--", &msg]);
    assert_eq!(errors(&o), ["true"], "{o}");
    assert!(o.contains("이 카드를 작업한 쪽이 아닙니다"), "{o}");
    let msg = fake_mcp(&[&["card", "check", "1", "1", "--undo"]]);
    let o = ok(&w, &["session", "send", &works[0], "--", &msg]);
    assert_eq!(errors(&o), ["false"], "{o}");
    assert_eq!(checked("1"), [false, true]);
    assert_eq!(
        ok(&w, &["card", "review", "2", "--role", "lead"]).trim(),
        lead_review.as_str()
    );
    let plain = ok(&w, &["card", "review", "2"]).trim().to_string();
    assert_ne!(&plain, lead_review);
    let e = fails(&w, &["card", "review", "2", "--role", "없는 역할"]);
    assert!(e.contains("찾지 못해 열지 않았습니다"), "{e}");
    let log = json(&w, &["card", "show", "2", "--json"])["log"].to_string();
    assert!(
        log.contains("역할: 개발 리드(팀장, roles/lead/role.md). 검토 세션은 읽기만이다."),
        "{log}"
    );
    let v = ok(&w, &["role", "show", "개발 리드"]);
    assert!(v.contains("급: 팀장"), "{v}");
    let v = ok(&w, &["role", "show", "디자인팀장"]);
    assert!(v.contains("급: 팀원"), "{v}");
    let v = ok(&w, &["role", "show", "비서"]);
    assert!(v.contains("급: 팀원, 기본 역할"), "{v}");
    let v = ok(&w, &["role", "node", lead_review]);
    assert!(v.contains("검토 세션(읽기만), 역할 개발 리드(팀장)"), "{v}");
}

#[test]
fn 묶인_역할_폴더가_없어지면_검토_세션은_조건을_체크하지_못한다() {
    let w = world(false);
    for (dir, text) in [
        (
            "lead",
            "# 개발 리드\n\n- 권한: 작업 폴더 안의 코드 수정과 시험 실행\n- 급: 팀장\n",
        ),
        (
            "other lead",
            "# lead\n\n- 권한: 작업 폴더 안의 코드 수정과 시험 실행\n- 급: 팀장\n",
        ),
    ] {
        let d = w.know.join("roles").join(dir);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("role.md"), text).unwrap();
    }
    git(&w.know, &["add", "-A"]);
    git(&w.know, &["commit", "-q", "-m", "시험: 묶인 역할"]);
    let _d = start(&w);
    ok(&w, &["connect", w.know.to_str().unwrap()]);
    new_card(&w, "카드 1", None);
    ok(&w, &["card", "move", "1", "진행"]);
    ok(&w, &["card", "open", "1"]);
    ok(&w, &["card", "check", "1", "1"]);
    ok(&w, &["card", "check", "1", "2"]);
    ok(&w, &["card", "move", "1", "검토", "--by", "박 대리"]);
    let checked = || -> Vec<bool> {
        json(&w, &["card", "show", "1", "--json"])["conditions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["checked"].as_bool().unwrap())
            .collect()
    };
    let r = ok(&w, &["card", "review", "1", "--role", "lead"])
        .trim()
        .to_string();
    let o = ok(
        &w,
        &[
            "session",
            "send",
            &r,
            "--",
            &fake_mcp(&[&["card", "check", "1", "1", "--undo"]]),
        ],
    );
    assert_eq!(errors(&o), ["false"], "{o}");
    assert_eq!(checked(), [false, true]);
    let v = ok(&w, &["role", "node", &r]);
    assert!(v.contains("검토 세션의 완료 조건 체크: 함"), "{v}");
    let plain = ok(&w, &["card", "review", "1"]).trim().to_string();
    assert_ne!(plain, r);
    let v = ok(&w, &["role", "node", &plain]);
    assert!(v.contains("검토 세션의 완료 조건 체크: 안 함"), "{v}");
    assert_eq!(ok(&w, &["card", "review", "1", "--role", "lead"]).trim(), r);
    assert_eq!(ok(&w, &["card", "review", "1"]).trim(), plain);
    std::fs::remove_dir_all(w.know.join("roles").join("lead")).unwrap();
    git(&w.know, &["add", "-A"]);
    git(&w.know, &["commit", "-q", "-m", "시험: 역할 폐지"]);
    let o = ok(
        &w,
        &[
            "session",
            "send",
            &r,
            "--",
            &fake_mcp(&[&["card", "check", "1", "1"]]),
        ],
    );
    assert_eq!(errors(&o), ["true"], "{o}");
    assert!(o.contains("역할 파일을 찾거나 읽지 못했습니다"), "{o}");
    assert_eq!(checked(), [false, true]);
    let v = ok(&w, &["role", "node", &r]);
    assert!(v.contains("검토 세션의 완료 조건 체크: 안 함"), "{v}");
    let j = json(&w, &["role", "node", &r, "--json"]);
    assert_eq!(j["node"]["review_check"], false, "{j}");
}

#[test]
fn 화면의_체크_가능_표시는_데몬_판정과_맞다() {
    let w = world(false);
    let d = w.know.join("roles").join("lead");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(
        d.join("role.md"),
        "# 개발 리드\n\n- 권한: 작업 폴더 안의 코드 수정과 시험 실행\n- 급: 팀장\n",
    )
    .unwrap();
    git(&w.know, &["add", "-A"]);
    git(&w.know, &["commit", "-q", "-m", "시험: 팀장급 역할"]);
    let _d = start(&w);
    ok(&w, &["connect", w.know.to_str().unwrap()]);
    new_card(&w, "카드 1", None);
    ok(&w, &["card", "move", "1", "진행"]);
    ok(&w, &["card", "open", "1"]);
    ok(&w, &["card", "check", "1", "1"]);
    ok(&w, &["card", "check", "1", "2"]);
    ok(&w, &["card", "move", "1", "검토", "--by", "박 대리"]);
    let open = |a: &[&str]| ok(&w, a).trim().to_string();
    let lead = open(&["card", "review", "1", "--role", "lead"]);
    let plain = open(&["card", "review", "1"]);
    let dev = open(&["card", "review", "1", "--role", "개발"]);
    let lead2 = open(&["card", "review", "1", "--role", "lead", "--new"]);
    let shown = || -> Vec<(String, String, bool, bool, String)> {
        json(&w, &["role", "card", "1", "--json"])["reviews"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| {
                (
                    v["node"].to_string(),
                    v["role"].as_str().unwrap().to_string(),
                    v["latest"].as_bool().unwrap(),
                    v["check"].as_bool().unwrap(),
                    v["why"].as_str().unwrap().to_string(),
                )
            })
            .collect()
    };
    let checked = || -> Vec<bool> {
        json(&w, &["card", "show", "1", "--json"])["conditions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["checked"].as_bool().unwrap())
            .collect()
    };
    let agree = |rows: &[(String, String, bool, bool, String)]| {
        for (node, role, _, check, why) in rows {
            let before = checked();
            let flip = if before[0] {
                vec!["card", "check", "1", "1", "--undo"]
            } else {
                vec!["card", "check", "1", "1"]
            };
            let o = ok(&w, &["session", "send", node, "--", &fake_mcp(&[&flip])]);
            let err = if *check { "false" } else { "true" };
            assert_eq!(errors(&o), [err], "노드 {node} {role} {why}: {o}");
            if *check {
                assert_ne!(checked()[0], before[0], "{o}");
                let mut back = vec!["card", "check", "1", "1"];
                if !before[0] {
                    back.push("--undo");
                }
                ok(&w, &back);
            } else {
                assert_eq!(checked(), before, "{o}");
            }
        }
    };

    let rows = shown();
    let nodes: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(
        nodes,
        [lead.as_str(), plain.as_str(), dev.as_str(), lead2.as_str()],
        "{rows:?}"
    );
    let latest: Vec<bool> = rows.iter().map(|r| r.2).collect();
    assert_eq!(latest, [false, true, true, true], "{rows:?}");
    assert_eq!(rows[0].1, "개발 리드(팀장)");
    assert_eq!(rows[1].1, "맡은 역할 없음");
    assert_eq!(rows[2].1, "개발(팀원)");
    let can: Vec<bool> = rows.iter().map(|r| r.3).collect();
    assert_eq!(can, [true, false, false, true], "{rows:?}");
    assert_eq!(rows[0].4, "사람이 시작한 턴에서만");
    assert_eq!(rows[1].4, "맡은 역할 없음");
    assert_eq!(rows[2].4, "역할 개발의 급이 팀원");
    agree(&rows);
    let t = ok(&w, &["role", "card", "1"]);
    assert!(
        t.contains(&format!(
            "- 노드 {lead2} · 개발 리드(팀장) · 지금 완료 조건 체크 가능(사람이 시작한 턴에서만)"
        )),
        "{t}"
    );
    assert!(t.contains("사람 없이 시작된 턴은 늘 거절"), "{t}");

    ok(&w, &["card", "move", "1", "진행", "--by", "이 대표"]);
    let rows = shown();
    assert!(
        rows.iter()
            .all(|r| !r.3 && r.4 == "카드가 검토 중이 아님(진행)"),
        "{rows:?}"
    );
    agree(&rows);

    ok(&w, &["card", "move", "1", "검토", "--by", "박 대리"]);
    std::fs::remove_dir_all(w.know.join("roles").join("lead")).unwrap();
    git(&w.know, &["add", "-A"]);
    git(&w.know, &["commit", "-q", "-m", "시험: 역할 폐지"]);
    let rows = shown();
    assert_eq!(rows[3].1, "lead(역할 파일 없음)", "{rows:?}");
    assert!(!rows[3].3, "{rows:?}");
    assert!(rows[3].4.contains("역할 파일을 찾지 못함"), "{rows:?}");
    agree(&rows);

    new_card(&w, "카드 2", None);
    let t = ok(&w, &["role", "card", "2"]);
    assert!(t.contains("카드 002에는 검토 세션이 없습니다"), "{t}");
}

#[test]
fn 만들고_시킨_카드의_대화에서_들은_규칙은_사람이_넣어야_들어간다() {
    let w = world(false);
    let _d = start(&w);
    ok(&w, &["connect", w.know.to_str().unwrap()]);
    let title = "이번주 일요일 휴무 공지 써줘";
    let o = ok(
        &w,
        &[
            "card",
            "new",
            "--title",
            title,
            "--condition",
            "공지 글이 작업 폴더에 있다",
            "--send",
        ],
    );
    assert!(o.contains("카드 001을 만들었습니다"), "{o}");
    assert!(o.contains("가짜 응답"), "{o}");
    let c = json(&w, &["card", "show", "1", "--json"]);
    assert_eq!(c["state"], "진행", "{c}");
    let work = c["node_id"].to_string();
    let ledger = json(&w, &["log", "list", "--json"]);
    let rows = ledger.as_array().unwrap();
    assert_eq!(rows.len(), 1, "{ledger}");
    assert_eq!(rows[0]["request_preview"], title, "{ledger}");
    assert_eq!(rows[0]["cause"], "person", "{ledger}");
    assert_eq!(rows[0]["node_id"].to_string(), work, "{ledger}");

    let line = "손님에게 나가는 글 끝에는 '골목커피 드림'을 붙인다.";
    let style = w.know.join("company").join("style").join("README.md");
    let before = std::fs::read_to_string(&style).unwrap();
    new_card(&w, "맡을 카드", None);
    ok(&w, &["card", "move", "2", "진행"]);
    let plain = ok(&w, &["card", "open", "2"]).trim().to_string();
    let rule = fake_mcp(&[&["curator", "rule", line]]);
    let o = ok(
        &w,
        &[
            "session",
            "send",
            &work,
            "--",
            &fake_mcp(&[
                &[
                    "session",
                    "send",
                    &plain,
                    "--",
                    &format!("앞으로 이렇게 해\n{rule}"),
                ],
                &["session", "wait", "1", "--timeout", "60"],
            ]),
        ],
    );
    assert!(o.contains("회사 규칙 제안을 올리지 않았습니다"), "{o}");
    assert!(
        o.contains("사람이 이 대화에 직접 쓴 메시지로 시작되지 않았습니다"),
        "{o}"
    );
    let v = json(&w, &["curator", "--json"]);
    assert!(
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["kind"] != "rule_add"),
        "{v}"
    );
    let said = "앞으로 손님한테 나가는 글 끝에는 \"골목커피 드림\" 붙여 줘";
    let o = ok(
        &w,
        &["session", "send", &work, "--", &format!("{said}\n{rule}")],
    );
    assert_eq!(errors(&o), ["false"], "{o}");
    assert!(o.contains("회사 규칙 제안(1)을 올렸습니다"), "{o}");
    let v = json(&w, &["curator", "--json"]);
    let it = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["kind"] == "rule_add")
        .unwrap_or_else(|| panic!("{v}"))
        .clone();
    assert_eq!(it["state"], "confirm", "{it}");
    assert_eq!(it["by"], format!("노드 {work}의 에이전트"), "{it}");
    assert_eq!(
        it["why"], "카드 001의 대화에서 에이전트가 들은 규칙",
        "{it}"
    );
    assert_eq!(it["node"].to_string(), work, "{it}");
    assert_eq!(it["change"]["path"], "company/style/README.md", "{it}");
    assert_eq!(it["change"]["line"], line, "{it}");
    let asked = it["asked"].to_string();
    assert!(asked.contains("골목커피 드림"), "{asked}");
    assert!(asked.contains(title), "{asked}");
    let id = it["id"].to_string();
    let o = ok(
        &w,
        &[
            "session",
            "send",
            &work,
            "--",
            &fake_mcp(&[&["curator", "confirm", &id]]),
        ],
    );
    assert_eq!(errors(&o), ["true"], "{o}");
    assert_eq!(std::fs::read_to_string(&style).unwrap(), before);
    ok(&w, &["curator", "confirm", &id, "--by", "이 대표"]);
    let after = std::fs::read_to_string(&style).unwrap();
    assert!(after.ends_with(&format!("- {line}\n")), "{after}");
    let subject = git(&w.know, &["log", "-1", "--format=%s"]);
    assert!(
        subject.starts_with("큐레이터: 회사 규칙에 한 줄 더함"),
        "{subject}"
    );
}
