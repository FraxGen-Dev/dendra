//! ```text
//! cargo build --workspace
//! cargo test -p dndr --test ui -- --ignored --test-threads=1 --nocapture
//! ```

#[path = "../../dendra-core/src/scratch.rs"]
mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use dendra_core::adapter::TurnOptions;
use dendra_core::board::State;
use dendra_core::paths;
use dndr::ui::action::{self, Api, PipeApi};
use dndr::ui::app::{App, Screen};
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

fn dndr(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dndr"))
        .envs([KO])
        .arg("--data-dir")
        .arg(dir)
        .arg("--no-start")
        .args(args)
        .output()
        .expect("dndr 실행")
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

fn json(dir: &Path, args: &[&str]) -> Value {
    serde_json::from_str(&ok(dir, args)).expect("JSON 출력")
}

fn start(dir: &Path, appdata: Option<&Path>) -> Daemon {
    let mut c = Command::new(env!("CARGO_BIN_EXE_dndr"));
    c.envs([KO])
        .arg("--data-dir")
        .arg(dir)
        .args(["daemon", "run"])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(a) = appdata {
        c.env("APPDATA", a);
        c.env(dendra_core::adapter::claude::ENV_EXE, a.join("claude"));
    }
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

fn knowledge_repo(root: &Path) -> PathBuf {
    let repo = root.join(dendra_core::paths::native(r"회사 자료\지식 저장소"));
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("template")
            .join("ko"),
        &repo,
    );
    git(&repo, &["init", "-q"]);
    git(&repo, &["config", "user.name", "시험 사용자"]);
    git(&repo, &["config", "user.email", "test@example.invalid"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "뼈대"]);
    repo
}

fn pipe_of(dir: &Path) -> String {
    let dir = paths::canonical_data_dir(dir).unwrap();
    paths::pipe_name(&dir)
}

fn key(c: KeyCode) -> KeyEvent {
    KeyEvent::new(c, KeyModifiers::NONE)
}

fn press(app: &mut App, keys: &[KeyCode]) {
    for k in keys {
        app.on_key(key(*k));
    }
}

fn typ(app: &mut App, s: &str) {
    for c in s.chars() {
        app.on_key(key(KeyCode::Char(c)));
    }
}

fn idle(app: &mut App) {
    assert!(app.wait_idle(Duration::from_secs(60)), "요청이 끝나지 않음");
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

fn move_to(app: &mut App, to: State, values: &[Option<&str>]) {
    press(app, &[KeyCode::Char('m')]);
    press(app, &[KeyCode::Up; 8]);
    let i = dendra_core::board::STATES
        .iter()
        .position(|s| *s == to)
        .unwrap();
    for _ in 0..i {
        press(app, &[KeyCode::Down]);
    }
    press(app, &[KeyCode::Enter]);
    for v in values {
        if let Some(v) = v {
            typ(app, v);
        }
        press(app, &[KeyCode::Enter]);
    }
    idle(app);
}

fn cli_refusal(dir: &Path, args: &[&str]) -> String {
    let out = dndr(dir, args);
    assert_eq!(out.status.code(), Some(1), "{args:?}");
    String::from_utf8_lossy(&out.stderr)
        .trim()
        .strip_prefix("dndr: ")
        .unwrap()
        .to_string()
}

#[test]
fn 화면의_동작으로_카드를_만들고_옮기고_체크하고_거절_문장을_그대로_보인다() {
    dendra_core::lang::with(dendra_core::lang::Lang::Ko, 화면의_동작으로_카드를_다루기);
}

fn 화면의_동작으로_카드를_다루기() {
    let root = temp_root("화면 동작");
    let data = root
        .0
        .join(dendra_core::paths::native(r"데몬 데이터\노드 저장소"));
    let appdata = root
        .0
        .join(dendra_core::paths::native(r"빈 AppData\Roaming"));
    std::fs::create_dir_all(&appdata).unwrap();
    let repo = knowledge_repo(&root.0);
    let _d = start(&data, Some(&appdata));
    let api: Arc<dyn Api> = Arc::new(PipeApi::new(&pipe_of(&data)));

    let mut app = App::new(api.clone(), TurnOptions::default());
    app.refresh_all();
    idle(&mut app);
    press(&mut app, &[KeyCode::Char('2')]);
    idle(&mut app);
    let not_connected = cli_refusal(&data, &["card", "list"]);
    assert_eq!(app.board_error.as_deref(), Some(not_connected.as_str()));
    assert!(screen_text(&app, 100, 30).contains("dndr connect"));
    ok(&data, &["connect", repo.to_str().unwrap()]);
    press(&mut app, &[KeyCode::Char('r')]);
    idle(&mut app);
    assert!(app.board_error.is_none());
    let commits0: usize = git(&repo, &["rev-list", "--count", "HEAD"])
        .trim()
        .parse()
        .unwrap();

    press(&mut app, &[KeyCode::Char('n')]);
    typ(&mut app, "결제 오류: 환불이 두 번 됨");
    press(&mut app, &[KeyCode::Enter]);
    typ(&mut app, "결제");
    press(&mut app, &[KeyCode::Enter]);
    typ(&mut app, "환불이 한 번만 된다");
    press(&mut app, &[KeyCode::Enter, KeyCode::Enter]);
    idle(&mut app);
    assert!(!app.status.error, "{:?}", app.status);
    assert!(
        app.status.text.starts_with("카드 001: 만들기 (커밋 "),
        "{:?}",
        app.status
    );
    let c = json(&data, &["card", "show", "1", "--json"]);
    assert_eq!(c["title"], "결제 오류: 환불이 두 번 됨");
    assert_eq!(c["service"], "결제");
    assert_eq!(c["state"], "대기");
    assert_eq!(c["conditions"][0]["text"], "환불이 한 번만 된다");
    assert!(repo.join(c["file"].as_str().unwrap()).is_file());
    assert_eq!(
        git(&repo, &["log", "-1", "--format=%s"]).trim(),
        "카드 001: 만들기"
    );
    let s = screen_text(&app, 120, 34);
    assert!(
        s.contains("대기 1") && s.contains("001 결제 오류: 환불이 두 번 됨"),
        "{s}"
    );

    let want = cli_refusal(&data, &["card", "move", "1", "검토"]);
    move_to(&mut app, State::Review, &[None]);
    assert!(app.status.error);
    assert_eq!(app.status.text, want);
    assert!(screen_text(&app, 200, 40).contains(&want), "{want}");

    move_to(&mut app, State::Doing, &[Some("김 개발")]);
    assert!(!app.status.error, "{:?}", app.status);
    assert!(
        app.status.text.starts_with("카드 001: 대기 → 진행"),
        "{:?}",
        app.status
    );
    assert_eq!(app.board_col, 1, "옮긴 카드를 따라간다");
    let want = cli_refusal(&data, &["card", "move", "1", "검토"]);
    move_to(&mut app, State::Review, &[None]);
    assert_eq!(
        (app.status.error, app.status.text.as_str()),
        (true, want.as_str())
    );
    press(&mut app, &[KeyCode::Char('c'), KeyCode::Enter]);
    idle(&mut app);
    assert!(
        app.status.text.contains("완료 조건 1 체크"),
        "{:?}",
        app.status
    );
    assert_eq!(
        json(&data, &["card", "show", "1", "--json"])["conditions"][0]["checked"],
        true
    );
    move_to(&mut app, State::Review, &[None]);
    assert!(
        app.status.text.starts_with("카드 001: 진행 → 검토"),
        "{:?}",
        app.status
    );
    let want = cli_refusal(&data, &["card", "move", "1", "완료", "--by", "김 개발"]);
    move_to(&mut app, State::Done, &[Some("김 개발")]);
    assert_eq!(
        (app.status.error, app.status.text.as_str()),
        (true, want.as_str())
    );
    move_to(&mut app, State::Done, &[Some("박 검토")]);
    assert!(
        app.status.text.starts_with("카드 001: 검토 → 완료"),
        "{:?}",
        app.status
    );
    assert_eq!(
        json(&data, &["card", "show", "1", "--json"])["state"],
        "완료"
    );
    press(&mut app, &[KeyCode::Char('z')]);
    let s = screen_text(&app, 150, 34);
    assert!(s.contains("닫힘 1") && s.contains("001 [완료]"), "{s}");
    assert!(s.contains("닫힌 카드: 완료 1, 취소 0, 종료 0"), "{s}");
    press(&mut app, &[KeyCode::Char('z')]);

    press(&mut app, &[KeyCode::Char('n')]);
    typ(&mut app, "카드사 API 연동");
    press(&mut app, &[KeyCode::Enter, KeyCode::Enter]);
    typ(&mut app, "연동 시험 통과");
    press(&mut app, &[KeyCode::Enter, KeyCode::Enter]);
    idle(&mut app);
    assert_eq!(app.selected_card().unwrap().number, 2);
    let want = cli_refusal(&data, &["card", "move", "2", "종료"]);
    move_to(&mut app, State::Ended, &[]);
    assert_eq!(
        (app.status.error, app.status.text.as_str()),
        (true, want.as_str())
    );
    let want = cli_refusal(&data, &["card", "move", "2", "막힘"]);
    move_to(&mut app, State::Blocked, &[None, None, None]);
    assert_eq!(
        (app.status.error, app.status.text.as_str()),
        (true, want.as_str())
    );
    move_to(
        &mut app,
        State::Blocked,
        &[
            Some("카드사의 API 키. 사유: 계약 전"),
            Some("김 개발"),
            None,
        ],
    );
    assert!(
        app.status.text.starts_with("카드 002: 대기 → 막힘"),
        "{:?}",
        app.status
    );
    let s = screen_text(&app, 160, 34);
    assert!(s.contains("기다림: 카드사의 API 키. 사유: 계약 전"), "{s}");
    let want = cli_refusal(&data, &["card", "move", "2", "취소", "--reason", "중복"]);
    move_to(&mut app, State::Cancelled, &[Some("중복"), None]);
    assert_eq!(
        (app.status.error, app.status.text.as_str()),
        (true, want.as_str())
    );

    press(&mut app, &[KeyCode::Char('s')]);
    idle(&mut app);
    assert!(!app.status.error, "{:?}", app.status);
    assert_eq!(app.screen, Screen::Session);
    let node = app.session_node.unwrap();
    let card2 = json(&data, &["card", "show", "2", "--json"]);
    assert_eq!(card2["node_id"].as_i64(), Some(node));
    idle(&mut app);
    let s = screen_text(&app, 120, 34);
    assert!(s.contains(&format!("세션: 노드 {node}")), "{s}");
    assert!(s.contains("카드 002 카드사 API 연동"), "{s}");
    assert!(s.contains("상태: 쉬는 중"), "{s}");
    assert!(s.contains("작업 폴더"), "{s}");
    assert!(s.contains("대장: 아직 없음"), "{s}");
    press(&mut app, &[KeyCode::Char('1')]);
    idle(&mut app);
    let s = screen_text(&app, 120, 34);
    assert!(
        s.contains("카드 002 카드사 API 연동") && s.contains(" card "),
        "{s}"
    );

    let nodes_before = ok(&data, &["node", "list", "--json"]);
    let cards_before = ok(&data, &["card", "list", "--json"]);
    let session_before = ok(&data, &["session", "show", &node.to_string(), "--json"]);
    let ledger_before = ok(&data, &["log", "list", "--json"]);
    let commits = git(&repo, &["rev-list", "--count", "HEAD"]);
    assert_eq!(
        commits.trim().parse::<usize>().unwrap(),
        commits0 + 2 + 4 + 1 + 1
    );
    press(&mut app, &[KeyCode::Char('q')]);
    assert!(app.quit);
    drop(app);
    std::thread::sleep(Duration::from_millis(300));
    assert!(dndr(&data, &["status"]).status.success());
    assert_eq!(ok(&data, &["node", "list", "--json"]), nodes_before);
    assert_eq!(ok(&data, &["card", "list", "--json"]), cards_before);
    assert_eq!(
        ok(&data, &["session", "show", &node.to_string(), "--json"]),
        session_before
    );
    assert_eq!(ok(&data, &["log", "list", "--json"]), ledger_before);
    assert_eq!(git(&repo, &["rev-list", "--count", "HEAD"]), commits);

    let mut app = App::new(api.clone(), TurnOptions::default());
    app.refresh_all();
    idle(&mut app);
    app.open_node(node);
    idle(&mut app);
    press(&mut app, &[KeyCode::Char('i')]);
    typ(&mut app, "안녕하세요");
    press(&mut app, &[KeyCode::Enter]);
    assert!(app.sending.contains_key(&node));
    idle(&mut app);
    assert!(app.sending.is_empty());
    assert!(app.status.error, "{:?}", app.status);
    idle(&mut app);
    let s = screen_text(&app, 140, 34);
    assert!(s.contains("대장 1: not_started(오류)"), "{s}");
    let l = json(&data, &["log", "list", "--json"]);
    assert_eq!(l.as_array().unwrap().len(), 1);
    assert_eq!(l[0]["node_id"].as_i64(), Some(node));
    drop(app);
    assert!(dndr(&data, &["status"]).status.success());
}

#[test]
fn 터미널이_아니면_화면을_열지_않고_데몬도_띄우지_않는다() {
    let root = temp_root("화면 데몬 없음");
    let data = root
        .0
        .join(dendra_core::paths::native(r"데몬 데이터\없는 데몬"));
    let bare = Command::new(env!("CARGO_BIN_EXE_dndr"))
        .envs([KO])
        .arg("--data-dir")
        .arg(&data)
        .arg("--tui")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(bare.status.code(), Some(2));
    let err = String::from_utf8_lossy(&bare.stderr);
    assert!(err.contains("dndr init"), "{err}");
    assert!(err.contains("--tui"), "{err}");
    assert!(err.contains("사용법: dndr"), "{err}");
    assert!(!data.exists(), "데몬을 띄우면 안 된다");
    let out = dndr(&data, &["ui"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("알 수 없는 대상: ui"));
    let out = Command::new(env!("CARGO_BIN_EXE_dndr"))
        .envs([KO])
        .arg("--data-dir")
        .arg(&data)
        .args(["--model", "haiku", "node", "list"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(!data.exists());
}

#[test]
#[ignore = "모델(haiku)을 부른다. cargo test -p dndr --test ui -- --ignored"]
fn 모델_화면에서_보내고_중단한다() {
    dendra_core::lang::with(dendra_core::lang::Lang::Ko, 화면에서_보내고_중단하기);
}

fn 화면에서_보내고_중단하기() {
    let root = temp_root("화면 모델");
    let data = root
        .0
        .join(dendra_core::paths::native(r"데몬 데이터\노드 저장소"));
    let work = root
        .0
        .join(dendra_core::paths::native(r"작업 폴더\화면 시험"));
    std::fs::create_dir_all(&work).unwrap();
    let _d = start(&data, None);
    let api: Arc<dyn Api> = Arc::new(PipeApi::new(&pipe_of(&data)));
    let id: i64 = ok(
        &data,
        &[
            "node",
            "add",
            "--kind",
            "request",
            "--title",
            "화면 모델 시험",
        ],
    )
    .trim()
    .parse()
    .unwrap();
    ok(
        &data,
        &[
            "session",
            "start",
            &id.to_string(),
            "--cwd",
            work.to_str().unwrap(),
        ],
    );
    let options = TurnOptions {
        model: Some("haiku".into()),
        tools: Some(String::new()),
        allowed_tools: Vec::new(),
        ..TurnOptions::default()
    };
    let mut app = App::new(api.clone(), options);
    app.refresh_all();
    idle(&mut app);
    app.open_node(id);
    idle(&mut app);

    press(&mut app, &[KeyCode::Char('i')]);
    typ(&mut app, "다음 낱말 하나만 그대로 답하십시오: 사과");
    press(&mut app, &[KeyCode::Enter]);
    idle(&mut app);
    assert!(!app.status.error, "{:?}", app.status);
    idle(&mut app);
    let s = screen_text(&app, 140, 34);
    println!("{s}");
    assert!(s.contains("사과"), "{s}");
    assert!(s.contains("대장 1: completed"), "{s}");
    let first_cost = json(&data, &["log", "show", "1", "--json"])["cost_usd"]
        .as_f64()
        .unwrap();

    let mut cli = Command::new(env!("CARGO_BIN_EXE_dndr"))
        .envs([KO])
        .arg("--data-dir")
        .arg(&data)
        .arg("--no-start")
        .args([
            "session",
            "send",
            &id.to_string(),
            "--model",
            "haiku",
            "--tools",
            "",
            "--",
        ])
        .arg("1부터 400까지의 숫자를 한 줄에 하나씩, 숫자마다 한국어 이름을 붙여 쓰십시오.")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("dndr session send");
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        app.refresh_session();
        idle(&mut app);
        if app
            .session
            .as_ref()
            .is_some_and(|s| s.info.running_pid.is_some())
        {
            break;
        }
        assert!(Instant::now() < deadline, "턴이 시작되지 않았다");
        std::thread::sleep(Duration::from_millis(200));
    }
    let s = screen_text(&app, 140, 34);
    assert!(s.contains("상태: 턴 진행 중"), "{s}");

    drop(app);
    std::thread::sleep(Duration::from_millis(1500));
    assert!(
        cli.try_wait().unwrap().is_none(),
        "명령줄의 send가 끝나 버렸다"
    );
    let (_, running) = action::load_tree(&*api).unwrap();
    assert!(
        running.contains(&id),
        "닫은 뒤에도 턴이 돌아야 한다: {running:?}"
    );

    let mut app = App::new(api.clone(), TurnOptions::default());
    app.refresh_all();
    idle(&mut app);
    app.open_node(id);
    idle(&mut app);
    let s = screen_text(&app, 140, 34);
    assert!(s.contains("상태: 턴 진행 중"), "{s}");
    press(&mut app, &[KeyCode::Char('x')]);
    idle(&mut app);
    assert!(!app.status.error, "{:?}", app.status);
    let status = cli.wait().unwrap();
    assert!(!status.success(), "중단된 send는 실패로 끝난다");
    app.refresh_session();
    idle(&mut app);
    let s = screen_text(&app, 140, 34);
    println!("{s}");
    assert!(s.contains("대장 2: aborted"), "{s}");
    let second = json(&data, &["log", "show", "2", "--json"]);
    let second_cost = second["cost_usd"].as_f64().unwrap_or(0.0);
    println!("모델 비용: 보내기 ${first_cost:.4}, 중단 ${second_cost:.4}");
    assert!(first_cost + second_cost < 0.05);
    let r = action::load_tree(&*api).unwrap();
    assert!(r.1.is_empty());
}
