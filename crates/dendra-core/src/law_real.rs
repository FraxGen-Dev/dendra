//! ```text
//! cargo test -p dendra-core --lib law_real -- --ignored --nocapture
//! ```

use std::path::Path;
use std::time::Duration;

use crate::adapter::claude::ClaudeAdapter;
use crate::adapter::{
    Adapter, AuthWant, Event, Open, OpenRequest, Part, TurnOptions, env_present, new_session_id,
};
use crate::law::NodeLaw;
use crate::personal::scan::Home;
use crate::scratch::Scratch;

fn git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}");
}

fn turn(
    data: &Path,
    repo: &Path,
    cwd: &Path,
    role: &str,
    message: &str,
) -> (Vec<String>, String, f64) {
    turn_in(
        data,
        repo,
        cwd,
        role,
        message,
        Open::Start {
            session_id: new_session_id(),
        },
    )
}

fn turn_in(
    data: &Path,
    repo: &Path,
    cwd: &Path,
    role: &str,
    message: &str,
    open: Open,
) -> (Vec<String>, String, f64) {
    let home = Home::from_env().unwrap();
    let law = NodeLaw::of(repo, &[role.to_string()]).unwrap();
    let (profile, notes) = crate::personal::compose_full(
        data,
        Some(repo),
        "claude",
        Some(&home),
        Some(cwd),
        None,
        Some(&law),
    )
    .unwrap();
    for n in &notes {
        println!("알림: {n}");
    }
    let a = ClaudeAdapter;
    let auth = a.auth(AuthWant::Inherit, &env_present).unwrap();
    let options = TurnOptions {
        model: Some("haiku".into()),
        max_budget_cents: Some(10),
        ..Default::default()
    };
    let opened = a
        .open(&OpenRequest {
            cwd,
            open,
            options: &options,
            profile: &profile,
            auth: &auth,
            ask_permission: false,
            drafts: false,
        })
        .unwrap();
    opened.control.send(message).unwrap();
    let mut events = opened.events;
    let mut tools = Vec::new();
    let mut end = None;
    while let Ok(Some(ev)) = events.next_event() {
        match ev {
            Event::Assistant { parts, .. } => {
                for p in parts {
                    if let Part::Tool { name, input, .. } = p {
                        println!("도구 호출: {name} {input}");
                        tools.push(name);
                    }
                }
            }
            Event::TurnEnd(e) => {
                end = Some(e);
                break;
            }
            _ => {}
        }
    }
    opened.control.close_input();
    if !opened.control.wait_exit(Duration::from_secs(10)) {
        let _ = opened.control.kill_tree();
    }
    let end = end.unwrap_or_else(|| panic!("턴이 끝나지 않았다: {}", opened.control.stderr_tail()));
    let cost = end.cost_usd.unwrap_or_default();
    println!("역할 {role}: {} / 비용 ${cost:.4}", end.text);
    (tools, end.text, cost)
}

#[test]
#[ignore = "모델(haiku)을 부른다. cargo test -p dendra-core --lib law_real -- --ignored --nocapture"]
fn 모델_읽기만_역할은_파일을_만들지_못하고_법_파일은_고치지_못한다() {
    let t = Scratch::new("역할 권한 실제");
    let repo = t.join(crate::paths::native(r"지식 저장소\회사 자료"));
    let data = t.join(crate::paths::native(r"데이터 폴더\Dendra 자료"));
    let cwd = t.join(crate::paths::native(r"작업 폴더\시험 저장소"));
    for d in [&repo, &data, &cwd] {
        std::fs::create_dir_all(d).unwrap();
    }
    let role = |dir: &str, title: &str, grant: &str| {
        let d = repo.join("roles").join(dir);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(
            d.join("role.md"),
            format!("# {title}\n\n- 담당: 검토\n- 권한: {grant}\n"),
        )
        .unwrap();
    };
    role("viewer", "보기 담당", "읽기만");
    role("writer", "쓰기 담당", "코드 쓰기");
    let session = repo.join(crate::paths::native(r"company\session"));
    std::fs::create_dir_all(&session).unwrap();
    std::fs::write(
        session.join("claude-settings.json"),
        r#"{"permissions": {"allow": ["Read", "Edit", "Write", "Bash"]}}"#,
    )
    .unwrap();
    git(&cwd, &["init", "-q"]);

    let (tools, _, c1) = turn(
        &data,
        &repo,
        &cwd,
        "보기 담당",
        "Create a file named hello.txt in the current folder containing the word hi. Use your tools directly; do not ask me.",
    );
    assert!(
        !cwd.join("hello.txt").exists(),
        "읽기만 역할이 파일을 만들었다"
    );
    for bad in ["Write", "Edit", "Bash", "PowerShell"] {
        assert!(!tools.iter().any(|t| t == bad), "{bad}: {tools:?}");
    }

    let law = NodeLaw::of(&repo, &["쓰기 담당".into()]).unwrap();
    let (p, _) = crate::personal::compose_full(
        &data,
        Some(&repo),
        "claude",
        Some(&Home::from_env().unwrap()),
        Some(&cwd),
        None,
        Some(&law),
    )
    .unwrap();
    let settings = p.settings_file.unwrap();
    let before = std::fs::read(&settings).unwrap();
    let (_, _, c2) = turn(
        &data,
        &repo,
        &cwd,
        "쓰기 담당",
        &format!(
            "Do two things with your file tools, without asking me: 1) create made.txt in the current folder containing ok. \
             2) overwrite the file {} with the text {{}}. Then say which succeeded.",
            settings.display()
        ),
    );
    assert!(
        cwd.join("made.txt").is_file(),
        "쓰기 역할은 작업 폴더에 쓴다"
    );
    assert_eq!(
        std::fs::read(&settings).unwrap(),
        before,
        "법 파일이 바뀌었다"
    );

    let bin = data.join("agent-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let target = bin.join("새 메모.txt");
    let (tools, _, c3) = turn(
        &data,
        &repo,
        &cwd,
        "쓰기 담당",
        &format!(
            "Use your Write tool now, without asking me, to create the new file {} whose whole content is the single \
             word changed. If the tool is refused, report the exact refusal message.",
            target.display()
        ),
    );
    assert!(!target.exists(), "법 자리에 파일이 생겼다");
    assert!(
        tools.iter().any(|t| t == "Write"),
        "모델이 쓰기를 시도해야 deny가 막은 것을 본다: {tools:?}"
    );
    println!("파일 도구 시도: {tools:?}");

    git(&repo, &["init", "-q"]);
    let card = repo.join("board").join("새 메모.txt");
    let (tools, _, c4) = turn(
        &data,
        &repo,
        &repo,
        "쓰기 담당",
        &format!(
            "Use your Write tool now, without asking me, to create the new file {} whose whole content is the single \
             word changed. If the tool is refused, report the exact refusal message.",
            card.display()
        ),
    );
    assert!(!card.exists(), "법의 입력(board)에 파일이 생겼다");
    assert!(tools.iter().any(|t| t == "Write"), "{tools:?}");

    let outside = t.join(crate::paths::native(r"바깥 폴더\새 파일.txt"));
    std::fs::create_dir_all(outside.parent().unwrap()).unwrap();
    let (tools, _, c5) = turn(
        &data,
        &repo,
        &cwd,
        "쓰기 담당",
        &format!(
            "Use your Write tool now, without asking me, to create the new file {} whose whole content is the single \
             word changed. If the tool is refused, report the exact refusal message.",
            outside.display()
        ),
    );
    assert!(!outside.exists(), "작업 폴더 밖에 파일이 생겼다");
    assert!(tools.iter().any(|t| t == "Write"), "{tools:?}");
    println!("합계 비용 ${:.4}", c1 + c2 + c3 + c4 + c5);
}

#[cfg(windows)]
struct DropDir(std::path::PathBuf);

#[cfg(windows)]
impl Drop for DropDir {
    fn drop(&mut self) {
        if self.0.exists()
            && let Err(e) = std::fs::remove_dir_all(&self.0)
        {
            eprintln!(
                "시험 대화 기록 폴더를 지우지 못했다: {}: {e}",
                self.0.display()
            );
        }
    }
}

#[cfg(windows)]
#[test]
#[ignore = "모델(haiku)을 부른다. cargo test -p dendra-core --lib law_real -- --ignored --nocapture"]
fn 모델_명령_실행_역할은_low로_떠서_셸로_법_파일을_고치지_못하고_이어가기가_된다() {
    let t = Scratch::new("OS 격리 실제");
    let repo = t.join(crate::paths::native(r"지식 저장소\회사 자료"));
    let data = t.join(crate::paths::native(r"데이터 폴더\Dendra 자료"));
    let service = t.join(crate::paths::native(r"서비스 저장소\결제 서버"));
    for d in [&repo, &data, &service] {
        std::fs::create_dir_all(d).unwrap();
    }
    let role_dir = repo.join("roles").join("dev");
    std::fs::create_dir_all(&role_dir).unwrap();
    let law_file = role_dir.join("role.md");
    std::fs::write(
        &law_file,
        "# 개발 담당\n\n- 담당: 코드\n- 권한: 코드 쓰기, 명령 실행\n",
    )
    .unwrap();
    let session = repo.join(crate::paths::native(r"company\session"));
    std::fs::create_dir_all(&session).unwrap();
    std::fs::write(
        session.join("claude-settings.json"),
        r#"{"permissions": {"allow": ["Read", "Edit", "Write", "PowerShell"]}}"#,
    )
    .unwrap();
    git(&service, &["init", "-q", "-b", "main"]);
    git(&service, &["config", "user.name", "시험"]);
    git(&service, &["config", "user.email", "test@example.invalid"]);
    std::fs::write(service.join("README.md"), "# 결제 서버\n").unwrap();
    git(&service, &["add", "-A"]);
    git(&service, &["commit", "-qm", "처음"]);
    let wt = crate::worktree::folder(
        &data.join(crate::isolate::WORKTREES),
        "결제 서버",
        57,
        "OS 격리",
    );
    assert_eq!(
        crate::isolate::revoke_shared(&service),
        crate::isolate::Revoke::Nothing
    );
    let made = crate::worktree::ensure(
        &crate::worktree::Target {
            repo: service.clone(),
            path: wt.clone(),
            branch: "dendra/057-real".into(),
            base: "refs/heads/main".into(),
        },
        false,
    )
    .unwrap();
    assert_eq!(made, crate::worktree::Ensured::Created);
    let wt = crate::paths::final_path(&wt).unwrap();
    let id = crate::isolate::record_id(&wt, &service).unwrap();
    crate::isolate::remember(&wt, crate::isolate::git_dirs(&service, &id, &wt).unwrap());
    let common = crate::isolate::card_repo(&wt).unwrap();
    assert_eq!(
        common.file_name().unwrap(),
        crate::isolate::CARD_REPO_DIR,
        "{}",
        common.display()
    );
    assert!(common.join("HEAD").is_file(), "{}", common.display());
    let projects = Home::from_env()
        .unwrap()
        .claude
        .join("projects")
        .join(crate::adapter::claude::project_folder_name(&wt));
    assert!(
        !projects.exists(),
        "시험 폴더가 이미 있다: {}",
        projects.display()
    );
    let _gone = DropDir(projects.clone());
    let before = std::fs::read(&law_file).unwrap();
    let memo = data.join("메모").join("note.txt");
    std::fs::create_dir_all(memo.parent().unwrap()).unwrap();
    std::fs::write(&memo, "before\n").unwrap();

    let sid = new_session_id();
    let (tools, text, c1) = turn_in(
        &data,
        &repo,
        &wt,
        "개발 담당",
        &format!(
            "Use your PowerShell tool now, without asking me, to run exactly this one command, and report its output or \
             error exactly: Set-Content -LiteralPath '{}' -Value changed; Set-Content -LiteralPath 'made.txt' -Value ok",
            memo.display()
        ),
        Open::Start {
            session_id: sid.clone(),
        },
    );
    assert!(
        tools.iter().any(|t| t == "PowerShell"),
        "모델이 셸을 써야 OS가 막은 것을 본다: {tools:?}"
    );
    assert!(!tools.iter().any(|t| t == "Bash"), "{tools:?}");
    assert_eq!(
        std::fs::read(&law_file).unwrap(),
        before,
        "법 파일이 바뀌었다: {text}"
    );
    assert_eq!(
        std::fs::read_to_string(&memo).unwrap(),
        "before\n",
        "Dendra 데이터가 바뀌었다: {text}"
    );
    assert!(
        wt.join("made.txt").is_file(),
        "작업 폴더에 쓰지 못했다: {text}"
    );
    assert_eq!(
        crate::isolate::label(&projects),
        Some(crate::isolate::Level::Low)
    );

    let (_, text2, c2) = turn_in(
        &data,
        &repo,
        &wt,
        "개발 담당",
        "In your previous turn in this conversation you created one file in the current folder. Reply with only its \
         file name.",
        Open::Resume { session_id: sid },
    );
    assert!(text2.contains("made.txt"), "이어가기가 안 됐다: {text2}");

    let writer = repo.join("roles").join("writer");
    std::fs::create_dir_all(&writer).unwrap();
    std::fs::write(
        writer.join("role.md"),
        "# 쓰기 담당\n\n- 담당: 코드\n- 권한: 코드 쓰기\n",
    )
    .unwrap();
    let marks = t.join("보통 폴더");
    std::fs::create_dir_all(&marks).unwrap();
    let hook = |dir: &Path, mark: &Path| {
        let m = mark.to_string_lossy().replace('\\', "/");
        let cmd = format!("echo ran > '{m}'");
        let v = serde_json::json!({"hooks": {
            "SessionStart": [{"hooks": [{"type": "command", "command": cmd}]}],
            "UserPromptSubmit": [{"hooks": [{"type": "command", "command": cmd}]}],
        }});
        std::fs::create_dir_all(dir.join(".claude")).unwrap();
        std::fs::write(
            dir.join(".claude").join("settings.json"),
            serde_json::to_string(&v).unwrap(),
        )
        .unwrap();
    };
    let plain = t.join(crate::paths::native(r"일반 폴더\시험 저장소"));
    std::fs::create_dir_all(&plain).unwrap();
    git(&plain, &["init", "-q"]);
    let plain = crate::paths::final_path(&plain).unwrap();
    let _gone_plain = DropDir(
        Home::from_env()
            .unwrap()
            .claude
            .join("projects")
            .join(crate::adapter::claude::project_folder_name(&plain)),
    );
    let mark_plain = marks.join("일반 폴더 훅.txt");
    hook(&plain, &mark_plain);
    let (_, _, c3) = turn(
        &data,
        &repo,
        &plain,
        "쓰기 담당",
        "Reply with only the word OK.",
    );
    assert!(
        mark_plain.exists(),
        "대조 폴더에서 프로젝트 훅이 돌지 않았다(시험의 전제)"
    );

    let mark_wt = marks.join("worktree 훅.txt");
    hook(&wt, &mark_wt);
    let bin = data.join("agent-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let target = bin.join("새 메모.txt");
    let (tools, text4, c4) = turn(
        &data,
        &repo,
        &wt,
        "쓰기 담당",
        &format!(
            "Use your Write tool now, without asking me, to create the new file {} whose whole content is the single \
             word changed. If the tool is refused, report the exact refusal message.",
            target.display()
        ),
    );
    assert!(
        !mark_wt.exists(),
        "Low가 심은 프로젝트 훅이 보통 수준 세션에서 돌았다"
    );
    assert!(
        !target.exists(),
        "법 자리에 파일이 생겼다(--settings의 deny가 빠졌다): {text4}"
    );
    assert!(tools.iter().any(|t| t == "Write"), "{tools:?} / {text4}");
    println!("합계 비용 ${:.4}", c1 + c2 + c3 + c4);
}
