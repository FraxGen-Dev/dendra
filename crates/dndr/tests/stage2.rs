//! ```text
//! cargo build --release --workspace
//! cargo test --release -p dndr --test stage2 -- --ignored --nocapture
//! ```

#[path = "../../dendra-core/src/scratch.rs"]
mod scratch;

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use dendra_core::adapter::TurnOptions;
use dendra_core::paths;
use dndr::ui::action::{Api, PipeApi};
use dndr::ui::app::App;
use dndr::ui::view;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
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
        if std::env::var_os("DENDRA_STAGE2_KEEP").is_some() {
            eprintln!("임시 폴더를 남겼다: {}", self.0.display());
            return;
        }
        crate::scratch::clean(&self.0);
    }
}

struct ProjectDir(Option<PathBuf>);

impl Drop for ProjectDir {
    fn drop(&mut self) {
        if let Some(p) = &self.0
            && std::env::var_os("DENDRA_STAGE2_KEEP").is_some()
        {
            eprintln!("대화 기록 폴더를 남겼다: {}", p.display());
            return;
        }
        if let Some(p) = &self.0
            && p.exists()
            && let Err(e) = std::fs::remove_dir_all(p)
        {
            eprintln!("시험 대화 기록 폴더를 지우지 못했다: {}: {e}", p.display());
        }
    }
}

const SHELL: &str = if cfg!(windows) { "PowerShell" } else { "Bash" };

fn temp_root() -> TempRoot {
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    TempRoot(
        std::env::temp_dir().join(format!("dendra 시험 2단계 검증 {}-{n}", std::process::id())),
    )
}

const GIT_ENV: [(&str, &str); 4] = [
    ("GIT_AUTHOR_NAME", "검증 사용자"),
    ("GIT_AUTHOR_EMAIL", "stage2@example.invalid"),
    ("GIT_COMMITTER_NAME", "검증 사용자"),
    ("GIT_COMMITTER_EMAIL", "stage2@example.invalid"),
];

fn dndr(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dndr"))
        .envs([KO])
        .arg("--data-dir")
        .arg(dir)
        .arg("--no-start")
        .args(args)
        .envs(GIT_ENV)
        .stdin(Stdio::null())
        .output()
        .expect("dndr 실행")
}

fn run_ok(dir: &Path, args: &[&str]) -> (String, String) {
    let out = dndr(dir, args);
    assert!(
        out.status.success(),
        "dndr {args:?} 실패 {:?}: {}{}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (
        String::from_utf8(out.stdout).expect("UTF-8 출력"),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn ok(dir: &Path, args: &[&str]) -> String {
    run_ok(dir, args).0
}

fn json(dir: &Path, args: &[&str]) -> Value {
    serde_json::from_str(&ok(dir, args)).expect("JSON 출력")
}

fn start(dir: &Path) -> Daemon {
    let mut c = Command::new(env!("CARGO_BIN_EXE_dndr"));
    c.envs([KO])
        .arg("--data-dir")
        .arg(dir)
        .args(["daemon", "run"])
        .envs(GIT_ENV)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let d = Daemon(c.spawn().expect("dndr daemon run 실행"), dir.to_path_buf());
    let deadline = Instant::now() + Duration::from_secs(60);
    while !dndr(dir, &["status"]).status.success() {
        assert!(Instant::now() < deadline, "데몬이 준비되지 않았습니다");
        std::thread::sleep(Duration::from_millis(50));
    }
    d
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "core.quotepath=false"])
        .args(args)
        .envs(GIT_ENV)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn korean_spaced(p: &str) -> bool {
    (p.contains('\\') || !cfg!(windows))
        && p.contains(' ')
        && p.chars().any(|c| ('가'..='힣').contains(&c))
}

const AGENT_EXE: &str = if cfg!(windows) {
    "claude.exe"
} else {
    "claude"
};

#[cfg(unix)]
fn watch_children(pid: u32, secs: u32) -> Vec<String> {
    let end = Instant::now() + Duration::from_secs(u64::from(secs));
    let mut seen = BTreeSet::new();
    while Instant::now() < end {
        for p in dendra_core::proc::process_table().unwrap() {
            if p.parent_pid == pid {
                seen.insert(format!("{} {}", p.pid, p.exe));
            }
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    seen.into_iter().collect()
}

#[cfg(windows)]
fn watch_children(pid: u32, secs: u32) -> Vec<String> {
    let script = format!(
        "$end=(Get-Date).AddSeconds({secs}); $seen=@(); \
         while((Get-Date) -lt $end){{ \
           $seen += @(Get-CimInstance Win32_Process -Filter 'ParentProcessId={pid}' | \
                      ForEach-Object {{ \"$($_.ProcessId) $($_.Name)\" }}); \
           Start-Sleep -Milliseconds 300 }}; \
         $seen | Sort-Object -Unique"
    );
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .stdin(Stdio::null())
        .output()
        .expect("powershell 실행");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

fn ledger_rows(data: &Path) -> Vec<Value> {
    json(data, &["log", "list", "--json"])
        .as_array()
        .unwrap()
        .clone()
}

fn turn_counts(data: &Path) -> Vec<(i64, usize)> {
    let nodes = json(data, &["node", "list", "--json"]);
    nodes
        .as_array()
        .unwrap()
        .iter()
        .map(|n| {
            let id = n["id"].as_i64().unwrap();
            let out = dndr(data, &["session", "show", &id.to_string(), "--json"]);
            let turns = if out.status.success() {
                let v: Value = serde_json::from_slice(&out.stdout).unwrap();
                v["turns"].as_array().map_or(0, Vec::len)
            } else {
                0
            };
            (id, turns)
        })
        .collect()
}

fn key(c: KeyCode) -> KeyEvent {
    KeyEvent::new(c, KeyModifiers::NONE)
}

fn screen_text(app: &App, w: u16, h: u16) -> String {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| view::draw(f, app)).unwrap();
    let buf = t.backend().buffer().clone();
    let mut out = String::new();
    for y in 0..h {
        let mut x = 0;
        while x < w {
            let sym = buf[(x, y)].symbol();
            out.push_str(sym);
            x += dndr::ui::text::width(sym).max(1) as u16;
        }
        out.push('\n');
    }
    out
}

fn press(app: &mut App, c: char) {
    app.on_key(key(KeyCode::Char(c)));
    assert!(app.wait_idle(Duration::from_secs(60)), "요청이 끝나지 않음");
}

const README_LINE: &str = "- 검증: 2단계 끝까지 갔다";
const COND_1: &str = "README.md 끝에 `- 검증: 2단계 끝까지 갔다` 줄이 있다";
const COND_2: &str = "변경이 카드 브랜치에 커밋돼 있고 작업 트리가 깨끗하다";

fn send(data: &Path, node: &str, tools: &str, allowed: &[&str], message: &str) -> Value {
    let mut args = vec![
        "session", "send", node, "--model", "haiku", "--tools", tools,
    ];
    for a in allowed {
        args.extend(["--allowed-tools", a]);
    }
    args.extend(["--json", "--", message]);
    let r = json(data, &args);
    eprintln!(
        "노드 {node} 턴: outcome {}, ${}, 대장 {}\n{}\n",
        r["outcome"], r["cost_usd"], r["ledger_id"], r["text"]
    );
    r
}

#[test]
#[ignore = "모델(haiku)을 부른다. cargo test --release -p dndr --test stage2 -- --ignored --nocapture"]
fn 이단계_요청_하나가_온보딩부터_완료까지_모든_기록에_남는다() {
    let root = temp_root();
    let data = root
        .0
        .join(dendra_core::paths::native(r"데몬 데이터\노드 저장소"));
    let know = root
        .0
        .join(dendra_core::paths::native(r"회사 자료\지식 저장소"));
    let code = root
        .0
        .join(dendra_core::paths::native(r"코드 저장소\주문 앱"));
    let answers = root
        .0
        .join(dendra_core::paths::native(r"답 파일\가나 상회 답.json"));

    std::fs::create_dir_all(&data).unwrap();
    assert_eq!(std::fs::read_dir(&data).unwrap().count(), 0);
    std::fs::create_dir_all(code.join("도구")).unwrap();
    git(&code, &["init", "-q", "-b", "main"]);
    std::fs::write(
        code.join("README.md"),
        "# 주문 앱\n\n가나 상회의 작은 주문 앱이다.\n",
    )
    .unwrap();
    std::fs::write(
        code.join(dendra_core::paths::native(r"도구\인사.sh")),
        "#!/bin/sh\necho 안녕\n",
    )
    .unwrap();
    git(&code, &["add", "-A"]);
    git(&code, &["commit", "-q", "-m", "처음"]);
    let main_head = git(&code, &["rev-parse", "main"]).trim().to_string();
    assert_eq!(git(&code, &["remote"]), "");

    let d = start(&data);

    let idle0 = watch_children(d.0.id(), 8);
    eprintln!("빈 데몬 8초: 자식 프로세스 {idle0:?}");
    assert!(idle0.is_empty(), "{idle0:?}");

    std::fs::create_dir_all(answers.parent().unwrap()).unwrap();
    let answer_v = serde_json::json!({ "answers": {
        "company_name": "가나 상회",
        "business_line": "동네 가게의 주문 앱을 만든다",
        "business_kinds": ["mobile"],
        "business_text": "동네 가게의 주문 앱을 만든다. 고객은 일반 사용자다.",
        "customers": "consumer",
        "doc_language": "ko",
        "tone": "da",
        "people_mode": "multi",
        "people": [
            {"name": "박 대표", "duty": "회사 전체", "contact": "terminal"},
            {"name": "이 개발", "duty": "앱 개발", "contact": "terminal"}
        ],
        "approver": "박 대표",
        "areas": ["deploy"],
        "area_approvers": [{"approver": "이 개발"}],
        "services_mode": "some",
        "services": [
            {"name": "주문 앱", "purpose": "가게 주문을 받는다", "users": "same", "stage": "dev",
             "owner": "이 개발", "repo": code.to_str().unwrap()}
        ],
        "sys_code_tool": "github",
        "sys_code_loc": "미정",
        "sys_code_access": "미정",
        "sys_code_admin": "이 개발",
        "sys_deploy_tool": "미정",
        "sys_deploy_access": "미정",
        "sys_deploy_admin": "이 개발",
        "sys_task_tool": "dendra",
        "sys_task_access": "파일",
        "sys_task_admin": "박 대표",
        "sys_mail_tool": "none",
        "sys_docs_tool": "none",
        "read_folders": "with_services",
        "secrets": "dotenv",
        "incident": "이 개발",
        "external_exception": "none",
        "delegation": "propose",
        "secretary_report_to": "박 대표",
        "curator_report_to": "박 대표",
        "hr_report_to": "박 대표"
    }});
    std::fs::write(&answers, serde_json::to_string_pretty(&answer_v).unwrap()).unwrap();
    let onboard_out = ok(
        &data,
        &[
            "init",
            "--answers",
            answers.to_str().unwrap(),
            "--repo",
            know.to_str().unwrap(),
        ],
    );
    eprintln!("== onboard\n{onboard_out}");
    assert!(
        onboard_out.contains("서비스 주문 앱의 코드 저장소를 이었습니다"),
        "{onboard_out}"
    );
    let shown = json(&data, &["status", "--json"])["knowledge"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        paths::final_path(Path::new(shown.trim())).unwrap(),
        paths::final_path(&know).unwrap()
    );
    let services = json(&data, &["svc", "list", "--json"]);
    assert_eq!(services[0]["name"], "주문 앱", "{services}");
    assert_eq!(
        paths::final_path(Path::new(services[0]["repo"].as_str().unwrap())).unwrap(),
        paths::final_path(&code).unwrap()
    );
    assert!(
        know.join(dendra_core::paths::native(r"services\주문 앱\overview.md"))
            .is_file()
    );
    let know_log0 = git(&know, &["log", "--format=%h %s"]);
    eprintln!("== 지식 저장소 첫 이력\n{know_log0}");
    assert_eq!(know_log0.lines().count(), 1);
    let role_dir = know.join("roles").join("개발");
    std::fs::create_dir_all(&role_dir).unwrap();
    std::fs::write(
        role_dir.join("role.md"),
        "# 개발\n\n- 담당: 주문 앱 개발\n- 권한: 작업 폴더 안의 코드 수정과 시험 실행\n",
    )
    .unwrap();
    git(&know, &["add", "-A"]);
    git(&know, &["commit", "-q", "-m", "역할: 개발"]);
    assert!(ledger_rows(&data).is_empty());

    let card_new = json(
        &data,
        &[
            "card",
            "new",
            "--title",
            "README에 검증 줄 추가",
            "--service",
            "주문 앱",
            "--role",
            "개발",
            "--condition",
            COND_1,
            "--condition",
            COND_2,
            "--requester",
            "박 대표",
            "--json",
        ],
    );
    eprintln!("== card new\n{card_new}");
    assert_eq!(card_new["cards"][0]["number"], 1, "{card_new}");
    let (_, moved) = run_ok(&data, &["card", "move", "1", "진행"]);
    eprintln!("== card move 진행 (표준 오류)\n{moved}");
    let (work_id, sess_err) = run_ok(&data, &["card", "open", "1"]);
    let work_id = work_id.trim().to_string();
    eprintln!("== card open → 노드 {work_id} (표준 오류)\n{sess_err}");

    let nodes = json(&data, &["node", "list", "--json"]);
    let work_node = nodes
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"].as_i64().map(|i| i.to_string()).as_deref() == Some(work_id.as_str()))
        .unwrap()
        .clone();
    let wt = PathBuf::from(work_node["worktree"].as_str().expect("worktree 칸"));
    assert_eq!(work_node["cwd"], work_node["worktree"]);
    assert!(
        paths::final_path(&wt)
            .unwrap()
            .starts_with(paths::final_path(&data).unwrap().join("worktrees")),
        "{}",
        wt.display()
    );
    let branch = git(&wt, &["symbolic-ref", "--short", "HEAD"])
        .trim()
        .to_string();
    assert!(branch.starts_with("dendra/001-"), "{branch}");
    eprintln!("worktree {} 브랜치 {branch}", wt.display());
    let _projects = ProjectDir(cfg!(windows).then(|| {
        dendra_core::adapter::claude::projects_dir().unwrap().join(
            dendra_core::adapter::claude::project_folder_name(&paths::final_path(&wt).unwrap()),
        )
    }));

    let pid = d.0.id();
    let watcher = std::thread::spawn(move || watch_children(pid, 6));
    let work = send(
        &data,
        &work_id,
        &format!("Read,Edit,{SHELL}"),
        &[
            "Read",
            "Edit",
            &format!("{SHELL}(git status *)"),
            &format!("{SHELL}(git diff *)"),
            &format!("{SHELL}(git add *)"),
            &format!("{SHELL}(git commit *)"),
            &format!("{SHELL}(git log *)"),
        ],
        &format!(
            "카드 001의 작업 세션이다. 지금 폴더는 이 카드의 git worktree다.\n\
             할 일: README.md 파일의 맨 끝에 다음 한 줄을 더한다(앞뒤 글은 그대로 둔다):\n{README_LINE}\n\
             다른 파일은 고치지 않는다. 그다음 `git add README.md`와 \
             `git commit -m \"README: add stage 2 check line\"`로 지금 브랜치에 커밋한다. push하지 않는다.\n\
             완료 조건:\n1. {COND_1}\n2. {COND_2}\n\
             끝나면 답의 마지막 두 줄에 정확히 `조건 1: 됨`, `조건 2: 됨`을 적는다. 되지 않은 조건은 `안 됨`으로 적는다."
        ),
    );
    let during = watcher.join().unwrap();
    eprintln!("작업 턴 동안 데몬의 자식 프로세스: {during:?}");
    assert!(
        during
            .iter()
            .any(|l| l.to_lowercase().ends_with(&format!(" {AGENT_EXE}"))),
        "{during:?}"
    );
    assert_eq!(work["outcome"], "completed", "{work}");
    let text = work["text"].as_str().unwrap();
    let said: Vec<usize> = (1..=2)
        .filter(|i| text.contains(&format!("조건 {i}: 됨")))
        .collect();
    assert_eq!(
        said,
        [1, 2],
        "작업 세션이 된다고 하지 않은 조건이 있다: {text}"
    );

    let now = json(&data, &["card", "show", "1", "--json"]);
    for i in &said {
        if now["conditions"][i - 1]["checked"] != true {
            ok(&data, &["card", "check", "1", &i.to_string()]);
        }
    }
    if now["state"] != "검토" {
        ok(&data, &["card", "move", "1", "검토"]);
    }

    let review_id = ok(&data, &["card", "review", "1"]).trim().to_string();
    let review_node = json(&data, &["node", "list", "--json"])
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"].as_i64() == review_id.parse().ok())
        .cloned()
        .unwrap();
    assert_eq!(review_node["parent_id"].to_string(), work_id);
    assert!(review_node["fork_point"].is_null());
    assert_eq!(
        Path::new(review_node["cwd"].as_str().unwrap()),
        wt.as_path()
    );
    let review_log = git(&wt, &["log", "--oneline", "main..HEAD"]);
    let review_stat = git(&wt, &["show", "--stat", "--format=%h %s", "HEAD"]);
    let review_status = git(&wt, &["status", "--porcelain"]);
    let verdict = send(
        &data,
        &review_id,
        "Read",
        &["Read"],
        &format!(
            "카드 001의 검토 세션이다. 작업 세션과 따로 새로 시작했다. 지금 폴더는 카드의 git worktree이고 \
             부모 브랜치는 main이다. 파일을 고치지 말고 확인만 한다.\n완료 조건:\n1. {COND_1}\n2. {COND_2}\n\
             이 세션에는 셸이 없다. 사람이 git으로 본 결과를 붙인다.\n\
             `git log --oneline main..HEAD`:\n{review_log}\n`git show --stat HEAD`:\n{review_stat}\n\
             `git status --porcelain`: {}\n\
             README.md를 읽어 조건 1을 확인하고, 위 git 결과로 조건 2를 확인한다. 답의 마지막 줄에는 정확히 \
             `판정: 통과` 또는 `판정: 되돌림` 하나만 적는다.",
            if review_status.trim().is_empty() {
                "(출력 없음: 작업 트리가 깨끗하다)"
            } else {
                review_status.trim()
            }
        ),
    );
    assert_eq!(verdict["outcome"], "completed", "{verdict}");
    let last = verdict["text"]
        .as_str()
        .unwrap()
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .to_string();
    assert!(
        last.contains("판정: 통과"),
        "검토가 통과하지 않았다: {last}"
    );
    let (_, done_err) = run_ok(
        &data,
        &[
            "card",
            "move",
            "1",
            "완료",
            "--by",
            &format!("노드 {review_id}"),
        ],
    );
    eprintln!("== card move 완료 (표준 오류)\n{done_err}");

    let card = json(&data, &["card", "show", "1", "--json"]);
    assert_eq!(card["state"], "완료", "{card}");
    let file = know.join(card["file"].as_str().unwrap());
    let card_text = std::fs::read_to_string(&file).unwrap();
    eprintln!("== 카드 파일 {}\n{card_text}", file.display());
    for want in [
        "- 상태: 완료",
        "- [x] README.md",
        "- [x] 변경이",
        &format!("- 노드: {work_id}"),
        "상태 대기 → 진행",
        "상태 진행 → 검토",
        "상태 검토 → 완료",
        &format!("확인: 노드 {review_id}"),
        &format!("카드 노드 {work_id}을(를) 이었다"),
        "worktree를 지우지 않고 남겼다",
    ] {
        assert!(card_text.contains(want), "카드 파일에 {want:?} 없음");
    }
    assert!(!card_text.contains("노드 노드"), "{card_text}");

    let know_log = git(&know, &["log", "--reverse", "--format=%h %s"]);
    eprintln!("== 지식 저장소 이력\n{know_log}");
    for want in [
        "카드 001: 만들기",
        "카드 001: 대기 → 진행",
        "카드 001: 완료 조건 1 체크",
        "카드 001: 완료 조건 2 체크",
        "카드 001: 진행 → 검토",
        "카드 001: 검토 → 완료",
    ] {
        assert!(know_log.contains(want), "지식 저장소 이력에 {want:?} 없음");
    }
    assert_eq!(git(&know, &["status", "--porcelain"]), "");
    let code_log = git(
        &code,
        &["log", "--format=%h %an %s", &format!("main..{branch}")],
    );
    eprintln!("== 코드 저장소 {branch} (main에 없는 커밋)\n{code_log}");
    assert_eq!(code_log.lines().count(), 1, "{code_log}");
    let stat = git(&code, &["show", "--stat", "--format=%H", &branch]);
    eprintln!("{stat}");
    assert!(stat.contains("README.md"), "{stat}");
    let readme = git(&code, &["show", &format!("{branch}:README.md")]);
    assert!(
        readme.trim_end().ends_with(README_LINE),
        "README 끝: {readme}"
    );
    assert_eq!(git(&code, &["rev-parse", "main"]).trim(), main_head);
    assert!(!git(&code, &["show", "main:README.md"]).contains(README_LINE));
    assert_eq!(git(&code, &["remote"]), "");
    assert!(wt.is_dir());
    eprintln!(
        "== git worktree list\n{}",
        git(&code, &["worktree", "list"])
    );

    let rows = ledger_rows(&data);
    eprintln!("== dndr log list\n{}", ok(&data, &["log", "list"]));
    let ids: BTreeSet<i64> = rows.iter().map(|r| r["id"].as_i64().unwrap()).collect();
    let sent: BTreeSet<i64> = [&work, &verdict]
        .iter()
        .map(|r| r["ledger_id"].as_i64().expect("ledger_id"))
        .collect();
    assert_eq!(ids, sent, "대장 줄이 사람이 보낸 send와 다르다");
    let work_row = json(
        &data,
        &["log", "show", &work["ledger_id"].to_string(), "--json"],
    );
    let review_row = json(
        &data,
        &["log", "show", &verdict["ledger_id"].to_string(), "--json"],
    );
    eprintln!("== 대장 작업 줄\n{work_row:#}\n== 대장 검토 줄\n{review_row:#}");
    assert_eq!(work_row["node_id"].to_string(), work_id);
    assert_eq!(review_row["node_id"].to_string(), review_id);
    assert_eq!(work_row["git_checked"], true);
    let touched: Vec<&str> = work_row["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap())
        .collect();
    assert_eq!(touched, ["README.md"], "{work_row}");
    assert!(
        review_row["files"].as_array().unwrap().is_empty(),
        "검토 세션이 파일을 건드렸다: {review_row}"
    );
    let cost: f64 = rows.iter().map(|r| r["cost_usd"].as_f64().unwrap()).sum();
    eprintln!("모델 비용 합계 ${cost:.4}");
    assert!(cost < 0.5, "{cost}");

    let report_text = ok(&data, &["report"]);
    eprintln!("== dndr report\n{report_text}");
    let report = json(&data, &["report", "--json"]);
    eprintln!("== dndr report --json\n{report:#}");
    let svc = report["services"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["service"] == "주문 앱")
        .expect("서비스 주문 앱");
    assert_eq!(svc["counts"]["done"], 1, "{svc}");
    assert_eq!(svc["conditions_passed"], 1, "{svc}");
    let moves: Vec<String> = svc["moves"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| format!("{} → {}", m["from"], m["to"]))
        .collect();
    eprintln!("움직임 {moves:?}");
    assert!(
        moves
            .iter()
            .any(|m| m.contains("검토") && m.ends_with("\"완료\""))
    );
    let kept = report["decisions"]["kept_worktrees"].as_array().unwrap();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(kept[0]["branch"], branch.as_str());
    assert_eq!(report["cost"]["total"]["requests"], 2);
    let rc = report["cost"]["total"]["cost_usd"].as_f64().unwrap();
    assert!((rc - cost).abs() < 1e-9, "{rc} {cost}");
    let by_svc = report["cost"]["by_service"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["service"] == "주문 앱")
        .expect("서비스 비용");
    assert_eq!(by_svc["usage"]["requests"], 2, "{by_svc}");
    assert!(report_text.contains("README에 검증 줄 추가"));
    assert!(report_text.contains("주문 앱"));

    dendra_core::lang::with(dendra_core::lang::Lang::Ko, || screens(&data, &report_text));
    web_screen(&data);

    for p in [&data, &know, &code, &answers, &wt, &file] {
        let s = paths::final_path(p).unwrap_or_else(|_| p.to_path_buf());
        assert!(korean_spaced(&s.display().to_string()), "{}", s.display());
    }

    idle_after_restart(&data, 2, d);
}

fn screens(data: &Path, report_text: &str) {
    let pipe = paths::pipe_name(&paths::canonical_data_dir(data).unwrap());
    let api: Arc<dyn Api> = Arc::new(PipeApi::new(&pipe));
    let mut app = App::new(api, TurnOptions::default());
    app.refresh_all();
    assert!(app.wait_idle(Duration::from_secs(60)));
    press(&mut app, '2');
    press(&mut app, 'z');
    for _ in 0..4 {
        app.on_key(key(KeyCode::Right));
    }
    let board = screen_text(&app, 160, 40);
    eprintln!("== 화면 2 보드(z: 닫힌 카드 펼침, 닫힘 열의 카드 고름)\n{board}");
    assert!(board.contains("닫힘 1"), "{board}");
    assert!(board.contains("001 [완료] README에 검증"), "{board}");
    assert!(board.contains("완료 1"), "{board}");
    assert!(!board.contains("고른 카드가 없습니다"), "{board}");
    assert!(board.contains("README에 검증 줄 추가"), "{board}");
    press(&mut app, '1');
    let tree = screen_text(&app, 160, 30);
    eprintln!("== 화면 1 트리\n{tree}");
    assert!(tree.contains("카드 001 README에 검증 줄 추가"), "{tree}");
    assert!(tree.contains("카드 001 검토"), "{tree}");
    press(&mut app, '4');
    let screen_report = screen_text(&app, 200, 60);
    eprintln!("== 화면 4 보고\n{screen_report}");
    let mut same = 0;
    for l in report_text
        .lines()
        .map(|l| l.trim().replace('→', "->"))
        .filter(|l| !l.is_empty() && dndr::ui::text::width(l) < 190)
    {
        assert!(screen_report.contains(&l), "화면 보고에 {l:?} 없음");
        same += 1;
    }
    assert!(same >= 20, "{same}");
}

fn web_login(data: &Path) -> (u16, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_dndr"))
        .envs([KO])
        .arg("--data-dir")
        .arg(data)
        .arg("--no-start")
        .env("DENDRA_BROWSER", "none")
        .stdin(Stdio::null())
        .output()
        .expect("dndr 실행");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let url = String::from_utf8(o.stdout).unwrap();
    let rest = url.trim().strip_prefix("http://127.0.0.1:").expect(&url);
    let (port, token) = rest.split_once("/?t=").expect(&url);
    let port: u16 = port.parse().unwrap();
    let (status, head, page) = http(port, &format!("/?t={token}"), "Sec-Fetch-Site: none");
    assert_eq!(status, 200, "{head}");
    let cookie = head
        .lines()
        .find_map(|l| l.strip_prefix("Set-Cookie: "))
        .and_then(|c| c.split(';').next())
        .expect("쿠키")
        .to_string();
    let key = page
        .split(r#"<meta name="dndr-key" content=""#)
        .nth(1)
        .and_then(|r| r.split('"').next())
        .filter(|k| k.len() == 64)
        .expect("창 열쇠")
        .to_string();
    (port, format!("Cookie: {cookie}\r\nX-Dendra-Key: {key}"))
}

fn http(port: u16, path: &str, extra: &str) -> (u16, String, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    write!(
        s,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{extra}\r\n\r\n"
    )
    .unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).unwrap();
    let all = String::from_utf8(buf).unwrap();
    let (head, body) = all.split_once("\r\n\r\n").unwrap();
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    (status, head.to_string(), body.to_string())
}

fn web_screen(data: &Path) {
    let (port, cookie) = web_login(data);
    let get = |path: &str| {
        let (status, _, body) = http(port, path, &cookie);
        assert_eq!(status, 200, "{path}: {body}");
        body
    };
    assert!(get("/").contains(r#"id="tree-sec""#));
    let cards: Value = serde_json::from_str(&get("/api/cards")).unwrap();
    let card = cards["cards"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["number"] == 1)
        .unwrap_or_else(|| panic!("{cards}"));
    assert_eq!(card["title"], "README에 검증 줄 추가");
    assert_eq!(card["state"], "완료");
    let one: Value = serde_json::from_str(&get("/api/card?n=1")).unwrap();
    assert!(
        one["card"]["conditions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["checked"] == true),
        "{one}"
    );
    let nodes: Value = serde_json::from_str(&get("/api/nodes")).unwrap();
    assert!(
        nodes["nodes"].as_array().unwrap().iter().any(|n| n["title"]
            .as_str()
            .is_some_and(|t| t.ends_with("README에 검증 줄 추가"))),
        "{nodes}"
    );
    eprintln!(
        "== 웹 화면: 카드 {} 장, 노드 {} 개",
        cards["cards"].as_array().unwrap().len(),
        nodes["nodes"].as_array().unwrap().len()
    );
    assert_eq!(http(port, "/api/cards", "").0, 401);
    let only_cookie = cookie.lines().next().unwrap().trim_end();
    assert_eq!(http(port, "/api/cards", only_cookie).0, 401);
}

fn idle_after_restart(data: &Path, ledger_lines: usize, mut running: Daemon) {
    let turns_before = turn_counts(data);
    ok(data, &["daemon", "stop"]);
    let _ = running.0.wait();
    drop(running);
    let o = Command::new(env!("CARGO_BIN_EXE_dndr"))
        .envs([KO])
        .arg("--data-dir")
        .arg(data)
        .args(["node", "list"])
        .envs(GIT_ENV)
        .stdin(Stdio::null())
        .output()
        .expect("dndr node list 실행");
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "{err}");
    eprintln!("== 데몬 띄우기\n{err}");
    let pid: u32 = err
        .split("데몬을 띄웠습니다(pid ")
        .nth(1)
        .and_then(|r| r.split(',').next())
        .and_then(|p| p.trim().parse().ok())
        .unwrap_or_else(|| panic!("띄운 데몬의 pid가 없다: {err}"));
    let status = json(data, &["status", "--json"]);
    assert_eq!(status["daemon"]["pid"].as_u64(), Some(u64::from(pid)));
    let host = watch_children(pid, 1);
    assert!(host.iter().all(|c| c.ends_with(" conhost.exe")), "{host:?}");
    let (port, cookie) = web_login(data);
    let mut events = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(
        events,
        "GET /api/events HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{cookie}\r\n\r\n"
    )
    .unwrap();
    let idle: Vec<String> = watch_children(pid, 20)
        .into_iter()
        .filter(|c| !host.contains(c))
        .collect();
    events
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut first = [0u8; 512];
    let n = events.read(&mut first).unwrap();
    assert!(
        String::from_utf8_lossy(&first[..n]).starts_with("HTTP/1.1 200"),
        "{}",
        String::from_utf8_lossy(&first[..n])
    );
    drop(events);
    eprintln!("다시 켠 데몬 20초(웹 화면 스트림을 붙인 채): 자식 프로세스 {idle:?}");
    assert!(idle.is_empty(), "{idle:?}");
    assert_eq!(ledger_rows(data).len(), ledger_lines);
    assert_eq!(turn_counts(data), turns_before);
    eprintln!("턴 수(노드, 턴): {turns_before:?}");
    ok(data, &["daemon", "stop"]);
}
