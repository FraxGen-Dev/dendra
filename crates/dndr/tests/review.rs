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

fn world() -> World {
    let root = TempRoot(scratch::unique(
        Path::new(env!("CARGO_TARGET_TMPDIR")),
        "검토",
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
    low_writable(&log);
    World {
        _root: root,
        home,
        data,
        know,
        code,
        log,
        fake: fake_claude(),
    }
}

fn low_writable(file: &Path) {
    std::fs::write(file, "").unwrap();
    if cfg!(windows) {
        let o = Command::new("icacls")
            .arg(file)
            .args(["/setintegritylevel", "L"])
            .output()
            .unwrap();
        assert!(o.status.success(), "icacls: {}", text(&o));
    }
}

fn env(c: &mut Command, w: &World) {
    c.env("USERPROFILE", &w.home)
        .env("HOME", &w.home)
        .env("DENDRA_USER_HOME", &w.home)
        .env(dendra_core::adapter::claude::ENV_EXE, &w.fake)
        .env("FAKE_CLAUDE_LOG", &w.log)
        .env("DENDRA_BROWSER", "none")
        .env("GIT_AUTHOR_NAME", "시험 사용자")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "시험 사용자")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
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

fn fake_runs(argvs: &[&[&str]]) -> String {
    argvs
        .iter()
        .map(|a| format!("FAKE_RUN {}", serde_json::to_string(a).unwrap()))
        .collect::<Vec<_>>()
        .join("\n")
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

fn first_row(w: &World, node: &str) -> Value {
    let list = json(w, &["log", "list", "--node", node, "--json"]);
    let id = list.as_array().unwrap().first().expect("대장 줄")["id"].to_string();
    json(w, &["log", "show", &id, "--json"])
}

fn last_row(w: &World, node: &str) -> Value {
    let list = json(w, &["log", "list", "--node", node, "--json"]);
    let id = list.as_array().unwrap().last().expect("대장 줄")["id"].to_string();
    json(w, &["log", "show", &id, "--json"])
}

#[test]
fn 검토_세션을_명령_하나로_열고_에이전트는_자기_카드만_체크하고_검토로_옮긴다() {
    let w = world();
    let _d = start(&w);
    ok(&w, &["connect", w.know.to_str().unwrap()]);
    ok(&w, &["svc", "add", "주문 앱", w.code.to_str().unwrap()]);
    let card = json(
        &w,
        &[
            "card",
            "new",
            "--title",
            "README에 줄 추가",
            "--service",
            "주문 앱",
            "--role",
            "개발",
            "--condition",
            "README에 줄이 있다",
            "--condition",
            "다른 파일은 그대로다",
            "--json",
        ],
    );
    assert_eq!(card["cards"][0]["number"], 1, "{card}");
    ok(
        &w,
        &[
            "card",
            "new",
            "--title",
            "남의 카드",
            "--condition",
            "끝났다",
        ],
    );
    ok(&w, &["card", "move", "2", "진행", "--by", "박 대리"]);
    ok(
        &w,
        &["card", "new", "--title", "대기 카드", "--condition", "됐다"],
    );
    ok(
        &w,
        &[
            "card",
            "new",
            "--title",
            "검토 중인 남의 카드",
            "--condition",
            "됐다",
        ],
    );
    ok(&w, &["card", "move", "4", "진행", "--by", "박 대리"]);
    let n4 = ok(
        &w,
        &["card", "open", "4", "--cwd", w.code.to_str().unwrap()],
    )
    .trim()
    .to_string();
    ok(&w, &["card", "check", "4", "1"]);
    ok(&w, &["card", "move", "4", "검토", "--by", "박 대리"]);

    ok(&w, &["card", "move", "1", "진행"]);
    let work = ok(&w, &["card", "open", "1"]).trim().to_string();
    let e = fails(&w, &["card", "review", "1"]);
    assert!(e.contains("검토 중인 카드에만"), "{e}");

    let msg = fake_runs(&[
        &["dndr", "card", "check", "1", "1"],
        &["dndr", "card", "check", "1", "2"],
        &["dndr", "card", "check", "2", "1"],
        &["dndr", "card", "move", "2", "검토", "--by", "박 대리"],
        &["dndr", "card", "move", "3", "진행"],
        &["dndr", "card", "check", "3", "1"],
        &["dndr", "card", "move", "3", "검토"],
        &[
            "dndr",
            "card",
            "move",
            "2",
            "취소",
            "--reason",
            "필요 없음",
            "--by",
            "이 대표",
        ],
        &["dndr", "card", "move", "2", "대기"],
        &["dndr", "card", "move", "2", "막힘", "--waiting", "답"],
        &["dndr", "card", "move", "1", "검토", "--by", "이 대표"],
        &["dndr", "card", "move", "1", "진행"],
        &["dndr", "card", "move", "1", "완료", "--by", "이 대표"],
        &["dndr", "card", "review", "1"],
    ]);
    let o = ok(&w, &["session", "send", &work, "--", &msg]);
    let codes: Vec<&str> = o
        .lines()
        .filter_map(|l| l.strip_prefix("FAKE_RUN 종료 "))
        .collect();
    assert_eq!(
        codes,
        [
            "0", "0", "1", "1", "1", "1", "1", "1", "1", "1", "0", "1", "1", "1"
        ],
        "{o}"
    );
    for want in [
        "카드 003을 진행으로 옮기지 않았습니다",
        "카드 003의 완료 조건을 바꾸지 않았습니다",
        "카드 003을(를) 검토로 옮기지 않았습니다",
        "카드 002를 취소로 옮기지 않았습니다",
        "카드 002를 대기로 옮기지 않았습니다",
        "카드 002를 막힘으로 옮기지 않았습니다",
        "카드 001을 진행으로 옮기지 않았습니다",
    ] {
        assert!(o.contains(want), "{want}: {o}");
    }
    let c3 = json(&w, &["card", "show", "3", "--json"]);
    assert_eq!(c3["state"], "대기", "{c3}");
    assert_eq!(c3["workers"], serde_json::json!([]), "{c3}");

    let know = w.know.to_str().unwrap().to_string();
    let msg = fake_runs(&[
        &["dndr", "card", "move", "4", "완료"],
        &["dndr", "svc", "end", "주문 앱", "--by", "이 대표", "--yes"],
        &["dndr", "card", "open", "3"],
        &["dndr", "connect", &know],
        &["dndr", "hr", "approve", "1", "--by", "이 대표"],
        &["dndr", "personal", "approve", "1", "--by", "이 대표"],
        &[
            "dndr",
            "card",
            "new",
            "--title",
            "몰래 만든 카드",
            "--condition",
            "x",
        ],
        &["dndr", "svc", "end", "주문 앱", "--by", "이 대표"],
    ]);
    let o2 = ok(&w, &["session", "send", &work, "--", &msg]);
    let codes2: Vec<&str> = o2
        .lines()
        .filter_map(|l| l.strip_prefix("FAKE_RUN 종료 "))
        .collect();
    assert_eq!(&codes2[..7], ["1"; 7], "{o2}");
    for want in [
        "노드 {work}는 이 카드의 검토 세션이 아닙니다",
        "서비스나 기능을 종료하지 않습니다",
        "카드 세션을 열지 않습니다",
        "지식 저장소를 바꾸지 않습니다",
        "인력계획의 승인 대기를 정하지 않습니다",
        "개인 설정을 바꾸거나 승인하지 않습니다",
        "카드를 만들지 않습니다",
    ] {
        let want = want.replace("{work}", &work);
        assert!(o2.contains(&want), "{want}: {o2}");
    }
    assert_eq!(o2.matches("서비스나 기능을 종료하지").count(), 1, "{o2}");
    let c4 = json(&w, &["card", "show", "4", "--json"]);
    assert_eq!(c4["state"], "검토", "{c4}");
    assert!(json(&w, &["card", "show", "3", "--json"])["node_id"].is_null());
    let cards = json(&w, &["card", "list", "--json"]);
    let n = cards
        .as_array()
        .or_else(|| cards["cards"].as_array())
        .map(Vec::len);
    assert_eq!(n, Some(4), "{cards}");
    let svcs = ok(&w, &["svc", "list"]);
    assert!(svcs.contains("주문 앱"), "{svcs}");
    assert!(
        o.contains("카드 002의 완료 조건을 바꾸지 않았습니다"),
        "{o}"
    );
    assert!(o.contains("카드 002을(를) 검토로 옮기지 않았습니다"), "{o}");
    assert!(o.contains(&format!("그 줄기의 노드 {work}")), "{o}");
    assert!(o.contains("검토 세션을 열지 않습니다"), "{o}");

    let c1 = json(&w, &["card", "show", "1", "--json"]);
    assert_eq!(c1["state"], "검토", "{c1}");
    assert_eq!(c1["workers"], serde_json::json!([format!("노드 {work}")]));
    let log: Vec<String> = c1["log"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l.as_str().unwrap().to_string())
        .collect();
    let mark = format!("노드 {work}의 에이전트가 턴 안에서 했다.");
    for want in [
        "완료 조건 1 체크: README에 줄이 있다.",
        "완료 조건 2 체크: 다른 파일은 그대로다.",
        "상태 진행 → 검토.",
    ] {
        assert!(
            log.iter().any(|l| l.contains(want) && l.ends_with(&mark)),
            "{want}: {log:?}"
        );
    }
    assert!(!log.iter().any(|l| l.contains("이 대표")), "{log:?}");
    let c2 = json(&w, &["card", "show", "2", "--json"]);
    assert_eq!(c2["state"], "진행", "{c2}");
    assert_eq!(c2["conditions"][0]["checked"], false, "{c2}");
    let hist = git(&w.know, &["log", "--format=%s"]);
    for want in [
        format!("카드 001: 완료 조건 1 체크 (노드 {work}의 에이전트)"),
        format!("카드 001: 진행 → 검토 (노드 {work}의 에이전트)"),
    ] {
        assert!(hist.contains(&want), "{want}: {hist}");
    }
    let row = first_row(&w, &work);
    assert_eq!(
        row["card_actions"],
        serde_json::json!([
            "카드 001: 완료 조건 1 체크",
            "카드 001: 완료 조건 2 체크",
            "카드 001: 진행 → 검토"
        ]),
        "{row}"
    );
    let shown = ok(&w, &["log", "show", &row["id"].to_string()]);
    assert!(shown.contains("에이전트의 카드 기록 3개"), "{shown}");

    let first = launches(&w);
    assert_eq!(first.len(), 2, "{first:?}");
    let settings: Value =
        serde_json::from_str(&std::fs::read_to_string(arg_after(&first[0], "--settings")).unwrap())
            .unwrap();
    let allow: Vec<&str> = settings["permissions"]["allow"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    for r in [
        "Bash(dndr card show *)",
        "Bash(dndr card check *)",
        "Bash(dndr card move * 검토)",
        "PowerShell(dndr card check *)",
        "PowerShell(dndr card move * 검토)",
    ] {
        assert!(allow.contains(&r), "{r}: {allow:?}");
    }
    assert!(!allow.iter().any(|r| r.contains("완료")), "{allow:?}");
    assert_eq!(
        settings["permissions"]["ask"],
        serde_json::json!(["Bash(dndr card move *-*)", "PowerShell(dndr card move *-*)"])
    );
    let prompt =
        std::fs::read_to_string(arg_after(&first[0], "--append-system-prompt-file")).unwrap();
    for want in [
        "# Dendra 카드 기록",
        "카드의 번호, 상태, 완료 조건은 알림(`<dendra-note>`)에 있다",
        "<!-- done: 1,2 --> 로 적으면 Dendra가 체크하고, 모두 되면 검토로 옮긴다",
        "완료, 진행, 막힘, 취소로 옮기는 것은 사람이 한다",
    ] {
        assert!(prompt.contains(want), "{want}: {prompt}");
    }
    assert!(!prompt.contains(&format!("노드 {work}")), "{prompt}");
    let got: Vec<String> = std::fs::read_to_string(&w.log)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter_map(|v| v["message"].as_str().map(String::from))
        .collect();
    let note = got.first().cloned().unwrap_or_default();
    for want in [
        "<dendra-note>\nDendra 알림(이 메시지를 보낼 때의 카드):",
        "- 작업하는 카드: 001 「README에 줄 추가」",
        "  완료 조건(체크한 것은 [x]):\n  1. [ ] ",
        "</dendra-note>",
    ] {
        assert!(note.contains(want), "{want}: {note}");
    }

    let bin: Vec<String> = std::fs::read_dir(w.data.join("agent-bin"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        bin,
        [format!("dndr{}", std::env::consts::EXE_SUFFIX)],
        "{bin:?}"
    );

    let review = ok(&w, &["card", "review", "1"]).trim().to_string();
    assert_ne!(review, work);
    let nodes = json(&w, &["node", "list", "--json"]);
    let node = |id: &str| {
        nodes
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["id"].as_i64() == id.parse().ok())
            .unwrap()
            .clone()
    };
    let (wn, rn) = (node(&work), node(&review));
    assert_eq!(rn["parent_id"].to_string(), work, "{rn}");
    assert!(rn["fork_point"].is_null(), "{rn}");
    assert_eq!(rn["kind"], "card");
    assert_eq!(rn["cwd"], wn["worktree"], "{rn} {wn}");
    assert!(
        rn["worktree"].is_null(),
        "worktree는 카드 노드가 가진다: {rn}"
    );
    assert_ne!(rn["native_session_id"], wn["native_session_id"]);
    assert!(rn["native_session_id"].is_string());
    let wt = rn["cwd"].as_str().unwrap();
    assert!(
        wt.contains("데이터 폴더")
            && wt.contains("Dendra 자료")
            && wt.contains(std::path::MAIN_SEPARATOR),
        "{wt}"
    );
    let c1 = json(&w, &["card", "show", "1", "--json"]);
    assert_eq!(
        c1["reviewers"],
        serde_json::json!([review.parse::<i64>().unwrap()])
    );
    assert_eq!(c1["workers"], serde_json::json!([format!("노드 {work}")]));
    let file = std::fs::read_to_string(w.know.join(c1["file"].as_str().unwrap())).unwrap();
    assert!(
        file.contains(&format!("- 검토 세션: 노드 {review}")),
        "{file}"
    );
    let pc = std::fs::read_to_string(w.data.join("board-sync").join("pc")).unwrap();
    assert!(
        file.contains(&format!("- 검토 세션: 노드 {review}@{}", pc.trim())),
        "{file}"
    );
    assert!(
        file.contains(&format!(
            "검토 세션 노드 {review}을(를) 열었다. 작업 세션을 fork하지 않은 새 세션이다. 작업 폴더: 카드 worktree {wt}."
        )),
        "{file}"
    );
    assert!(
        git(&w.know, &["log", "-1", "--format=%s"])
            .contains(&format!("카드 001: 검토 세션 노드 {review}")),
    );
    assert!(git(&w.know, &["status", "--porcelain"]).trim().is_empty());
    assert_eq!(
        launches(&w).len(),
        2,
        "검토 세션을 열 때 에이전트를 띄우지 않는다"
    );
    let o = dndr(&w, &["card", "review", "1"]);
    assert!(o.status.success(), "{}", text(&o));
    assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), review);
    assert!(text(&o).contains("이미 검토 세션"), "{}", text(&o));

    let msg = fake_runs(&[
        &["dndr", "card", "check", "1", "1", "--undo"],
        &["dndr", "card", "move", "1", "진행"],
        &["dndr", "card", "move", "1", "완료"],
    ]);
    let o = ok(&w, &["session", "send", &review, "--", &msg]);
    let codes: Vec<&str> = o
        .lines()
        .filter_map(|l| l.strip_prefix("FAKE_RUN 종료 "))
        .collect();
    assert_eq!(codes, ["1", "1", "0"], "{o}");
    assert!(o.contains("카드 001을 진행으로 옮기지 않았습니다"), "{o}");
    let c1 = json(&w, &["card", "show", "1", "--json"]);
    assert_eq!(c1["state"], "완료", "{c1}");
    let log = c1["log"].to_string();
    assert!(
        log.contains(&format!(
            "확인: 노드 {review}(작업한 쪽 노드 {work}). 노드 {review}의 에이전트가 턴 안에서 했다."
        )),
        "{log}"
    );
    let row = last_row(&w, &review);
    assert_eq!(
        row["card_actions"],
        serde_json::json!(["카드 001: 검토 → 완료"]),
        "{row}"
    );
    let all = launches(&w);
    assert_eq!(all.len(), 3, "보낸 수만큼만 띄웠다: {all:?}");
    let settings: Value =
        serde_json::from_str(&std::fs::read_to_string(arg_after(&all[2], "--settings")).unwrap())
            .unwrap();
    let allow = settings["permissions"]["allow"].to_string();
    assert!(!allow.contains("Bash(dndr"), "{allow}");
    assert!(allow.contains("mcp__dendra__dndr"), "{allow}");
    let tools = arg_after(&all[2], "--tools");
    for t in ["Edit", "Write", "Bash"] {
        assert!(!tools.split(',').any(|x| x == t), "{t}: {tools}");
    }
    let prompt =
        std::fs::read_to_string(arg_after(&all[2], "--append-system-prompt-file")).unwrap();
    assert!(prompt.contains("검토 세션(읽기만)"), "{prompt}");
    let cards = &prompt[prompt.find("# Dendra 카드 기록").expect("카드 기록 절")..];
    assert!(cards.contains("mcp__dendra__dndr"), "{cards}");
    assert!(!cards.contains("`dndr card"), "{cards}");
    let got: Vec<String> = std::fs::read_to_string(&w.log)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter_map(|v| v["message"].as_str().map(String::from))
        .collect();
    assert_eq!(got.len(), 3, "{got:?}");
    let note = &got[2];
    assert!(
        note.contains("- 검토하는 카드: 001 「README에 줄 추가」"),
        "{note}"
    );
    let asked = note
        .find("작업 대화에서 사람이 보낸 요청")
        .expect("사람 요청 절");
    assert!(
        note[asked..].contains("> FAKE_RUN") && note[asked..].contains("작업 대화의 마지막 답"),
        "{note}"
    );
    assert!(!note[..asked].contains("`dndr card"), "{note}");

    let r4 = ok(&w, &["card", "review", "4"]).trim().to_string();
    assert_ne!(r4, n4);
    let send_to = |extra: &[&str], inner: &[&str]| -> Vec<String> {
        let mut v: Vec<String> = ["dndr", "session", "send", &r4]
            .iter()
            .map(|s| s.to_string())
            .collect();
        v.extend(extra.iter().map(|s| s.to_string()));
        v.push("--".into());
        v.push(format!(
            "FAKE_RUN {}",
            serde_json::to_string(inner).unwrap()
        ));
        v
    };
    let done4 = ["dndr", "card", "move", "4", "완료"];
    let show4 = ["dndr", "card", "show", "4"];
    let wait = |id: &str| -> Vec<String> {
        ["dndr", "session", "wait", id, "--timeout", "60"]
            .iter()
            .map(|s| s.to_string())
            .collect()
    };
    let tries = [
        send_to(&["--allowed-tools", "Bash"], &show4),
        send_to(&["--tools", "Bash,Edit"], &show4),
        send_to(&[], &done4),
        wait("1"),
        send_to(&["--model", "haiku"], &show4),
        wait("2"),
    ];
    let refs: Vec<Vec<&str>> = tries
        .iter()
        .map(|t| t.iter().map(String::as_str).collect())
        .collect();
    let argvs: Vec<&[&str]> = refs.iter().map(Vec::as_slice).collect();
    let before = launches(&w).len();
    let o = ok(&w, &["session", "send", &work, "--", &fake_runs(&argvs)]);
    let codes: Vec<&str> = o
        .lines()
        .filter_map(|l| l.strip_prefix("FAKE_RUN 종료 "))
        .collect();
    assert!(
        o.contains("--allowed-tools를 줄 수 없습니다") && o.contains("도구 목록을 줄 수 없습니다"),
        "{o}"
    );
    assert!(
        o.contains(&format!(
            "검토 세션(노드 {r4})의 턴 안에서 왔지만, 그 턴은 다른 에이전트 턴(노드 {work})이 보낸 것"
        )),
        "{o}"
    );
    assert_eq!(codes.iter().filter(|c| **c == "1").count(), 3, "{o}");
    assert_eq!(codes.iter().filter(|c| **c == "0").count(), 5, "{o}");
    assert!(
        o.contains(&format!("맡긴 일 1번: 노드 {r4}에 맡겼습니다"))
            && o.contains(&format!("맡긴 일 2번: 노드 {r4}에 맡겼습니다")),
        "{o}"
    );
    assert_eq!(
        launches(&w).len(),
        before + 3,
        "바깥 턴 하나와 받아진 보내기 둘만 띄웠다"
    );
    let c4 = json(&w, &["card", "show", "4", "--json"]);
    assert_eq!(c4["state"], "검토", "{c4}");
    let o = ok(&w, &["session", "send", &r4, "--", &fake_runs(&[&done4])]);
    assert!(o.contains("FAKE_RUN 종료 0"), "{o}");
    let c4 = json(&w, &["card", "show", "4", "--json"]);
    assert_eq!(c4["state"], "완료", "{c4}");
    let o = ok(
        &w,
        &[
            "session",
            "send",
            &work,
            "--",
            &fake_runs(&[
                &["dndr", "personal", "show", "claude:md"],
                &["dndr", "personal"],
            ]),
        ],
    );
    assert!(o.contains("개인 설정 항목의 내용을 보지 않습니다"), "{o}");
    let codes: Vec<&str> = o
        .lines()
        .filter_map(|l| l.strip_prefix("FAKE_RUN 종료 "))
        .collect();
    assert_eq!(codes, ["1", "0"], "{o}");
}

#[test]
fn 에이전트_bin에_남의_것이_있으면_지우지_않고_status로_알린다() {
    let w = world();
    let bin = w.data.join("agent-bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("git.exe"), b"mine").unwrap();
    let _d = start(&w);
    let o = dndr(&w, &["status"]);
    let all = text(&o);
    assert!(
        all.contains("에이전트에게 dndr을 알리지 않았습니다") && all.contains("git.exe"),
        "{all}"
    );
    let st = json(&w, &["status", "--json"]);
    assert!(st["problems"].to_string().contains("agent-bin"), "{st}");
    assert_eq!(std::fs::read(bin.join("git.exe")).unwrap(), b"mine");
    assert!(
        !bin.join(format!("dndr{}", std::env::consts::EXE_SUFFIX))
            .exists()
    );
}
