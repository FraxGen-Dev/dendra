#[path = "../../dendra-core/src/scratch.rs"]
mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;

const CRED: &str = "CRED-로그인-정보-c030-7f3a";
const CODEX_CRED: &str = "CODEX-AUTH-c030-91be";
const KEY_VALUE: &str = "sk-ant-가짜-키-값-c030-5d21";

struct TempRoot(PathBuf);

impl Drop for TempRoot {
    fn drop(&mut self) {
        crate::scratch::clean(&self.0);
    }
}

struct World {
    _root: TempRoot,
    home: PathBuf,
    appdata: PathBuf,
    data: PathBuf,
    repo: PathBuf,
    log: PathBuf,
    fake: PathBuf,
}

struct Daemon<'a>(Child, &'a World);

impl Drop for Daemon<'_> {
    fn drop(&mut self) {
        let _ = dndr(self.1, &["--no-start", "daemon", "stop"], false);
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

fn git(dir: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", text(&o));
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

const RULES: &str = "# 넘기기\n\n## 규칙\n- 기획 → 개발: 기획대로 만든 것이 시험을 통과한다\n\n## 상한\n- 넘기는 횟수: 3\n- 비용(USD): 1\n- 권한 방식: dontAsk\n";

fn world() -> World {
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = TempRoot(
        PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("dendra 시험 무인 {}-{n}", std::process::id())),
    );
    let home = root.0.join(dendra_core::paths::native(r"홈 폴더\김 직원"));
    let claude = home.join(".claude");
    let codex = home.join(".codex");
    std::fs::create_dir_all(&claude).unwrap();
    std::fs::create_dir_all(&codex).unwrap();
    std::fs::write(
        claude.join(".credentials.json"),
        format!("{{\"claudeAiOauth\":{{\"accessToken\":\"{CRED}\"}}}}"),
    )
    .unwrap();
    std::fs::write(
        codex.join("auth.json"),
        format!("{{\"t\":\"{CODEX_CRED}\"}}"),
    )
    .unwrap();
    std::fs::write(claude.join("CLAUDE.md"), "# 말투\n- 짧게 쓴다.\n").unwrap();
    std::fs::write(codex.join("AGENTS.md"), "# 규칙\n- 한국어.\n").unwrap();

    let appdata = root.0.join(dendra_core::paths::native(r"앱 자료\Roaming"));
    let bin = appdata.join(dendra_core::paths::native(
        r"npm\node_modules\@anthropic-ai\claude-code\bin",
    ));
    std::fs::create_dir_all(&bin).unwrap();
    let fake = bin.join(format!("claude{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(fake_claude(), &fake).unwrap();
    std::fs::write(
        appdata.join("npm").join("claude.cmd"),
        "@ECHO off\r\n\"%dp0%\\node_modules\\@anthropic-ai\\claude-code\\bin\\claude.exe\"   %*\r\n",
    )
    .unwrap();

    let repo = root
        .0
        .join(dendra_core::paths::native(r"회사 자료\지식 저장소"));
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("template")
            .join("ko"),
        &repo,
    );
    std::fs::write(repo.join("board").join("handoff.md"), RULES).unwrap();
    for (dir, title) in [("plan", "기획"), ("dev", "개발"), ("ops", "운영")] {
        let d = repo.join("roles").join(dir);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(
            d.join("role.md"),
            format!("# {title}\n\n- 권한: 작업 폴더 안의 코드 수정과 시험 실행\n"),
        )
        .unwrap();
    }
    git(&repo, &["init", "-q"]);
    git(&repo, &["config", "user.name", "시험 사용자"]);
    git(&repo, &["config", "user.email", "test@example.invalid"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "뼈대"]);

    let data = root
        .0
        .join(dendra_core::paths::native(r"데이터 폴더\Dendra 자료"));
    let log = root.0.join("가짜 claude 기록.jsonl");
    World {
        _root: root,
        home,
        appdata,
        data,
        repo,
        log,
        fake,
    }
}

fn env(c: &mut Command, w: &World, key: bool) {
    c.env("USERPROFILE", &w.home)
        .env("HOME", &w.home)
        .env("DENDRA_USER_HOME", &w.home)
        .env("APPDATA", &w.appdata)
        .env("DENDRA_CLAUDE", &w.fake)
        .env("FAKE_CLAUDE_LOG", &w.log)
        .env("DENDRA_BROWSER", "none")
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("CODEX_HOME")
        .env_remove("ANTHROPIC_AUTH_TOKEN")
        .env_remove("CLAUDE_CODE_OAUTH_TOKEN")
        .env_remove("CLAUDE_CODE_USE_BEDROCK")
        .env_remove("CLAUDE_CODE_USE_VERTEX")
        .env_remove("CLAUDE_CODE_USE_FOUNDRY");
    if key {
        c.env("ANTHROPIC_API_KEY", KEY_VALUE);
    } else {
        c.env_remove("ANTHROPIC_API_KEY");
    }
}

fn dndr(w: &World, args: &[&str], key: bool) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_dndr"));
    c.arg("--data-dir").arg(&w.data).args(args);
    env(&mut c, w, key);
    c.output().expect("dndr 실행")
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn ok(w: &World, args: &[&str]) -> String {
    let o = dndr(w, args, false);
    assert!(o.status.success(), "dndr {args:?}: {}", text(&o));
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn json(w: &World, args: &[&str]) -> Value {
    serde_json::from_str(&ok(w, args)).expect("JSON")
}

fn start(w: &World, key: bool) -> Daemon<'_> {
    let mut c = Command::new(env!("CARGO_BIN_EXE_dndr"));
    c.arg("--data-dir")
        .arg(&w.data)
        .args(["daemon", "run"])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    env(&mut c, w, key);
    let d = Daemon(c.spawn().expect("데몬"), w);
    let deadline = Instant::now() + Duration::from_secs(60);
    while !dndr(w, &["--no-start", "status"], false).status.success() {
        assert!(Instant::now() < deadline, "데몬이 준비되지 않았습니다");
        std::thread::sleep(Duration::from_millis(50));
    }
    d
}

fn wait_ledger(w: &World, cause: &str, n: usize) -> Vec<Value> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let list = json(w, &["log", "list", "--json"]);
        let rows: Vec<Value> = list
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["cause"] == cause)
            .cloned()
            .collect();
        if rows.len() >= n {
            return rows
                .iter()
                .map(|r| json(w, &["log", "show", &r["id"].to_string(), "--json"]))
                .collect();
        }
        assert!(
            Instant::now() < deadline,
            "{cause} 줄 {n}개를 기다리다 시간이 지났다: {list}"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn fake_log(w: &World) -> Vec<Value> {
    std::fs::read_to_string(&w.log)
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .filter(|v| v.get("args").is_some())
        .collect()
}

fn fake_run(argv: &[&str]) -> String {
    format!("FAKE_RUN {}", serde_json::to_string(argv).unwrap())
}

fn fake_messages(w: &World) -> Vec<String> {
    std::fs::read_to_string(&w.log)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter_map(|v| v.get("message").and_then(|m| m.as_str()).map(String::from))
        .collect()
}

fn has_args(v: &Value, want: &[&str]) -> bool {
    let a: Vec<&str> = v["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap())
        .collect();
    a.windows(want.len()).any(|win| win == want)
}

fn new_card(w: &World, title: &str, role: &str) -> u32 {
    let v = json(
        w,
        &[
            "card",
            "new",
            "--title",
            title,
            "--role",
            role,
            "--condition",
            &format!("{title}이(가) 끝났다"),
            "--json",
        ],
    );
    v["cards"][0]["number"].as_u64().expect("카드 번호") as u32
}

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

#[test]
fn 예약과_트리거와_넘기기가_사람_없이_돌고_로그인_정보_파일은_열지_않는다() {
    let w = world();
    #[cfg(windows)]
    let cred = w.home.join(".claude").join(".credentials.json");
    #[cfg(windows)]
    let codex = w.home.join(".codex").join("auth.json");

    #[cfg(windows)]
    {
        let probe = w.home.join(".claude").join("시험 장치.json");
        std::fs::write(&probe, "{}").unwrap();
        let watch = oplock::Watch::new(&probe);
        assert!(!watch.opened(), "아무도 열지 않았는데 깨졌다");
        let _ = std::fs::read(&probe).unwrap();
        assert!(watch.opened(), "연 것을 잡지 못했다(장치가 쓸모없다)");
    }
    #[cfg(windows)]
    let watches = [oplock::Watch::new(&cred), oplock::Watch::new(&codex)];

    {
        let _d = start(&w, false);
        ok(&w, &["connect", w.repo.to_str().unwrap()]);
        let card = new_card(&w, "문의 확인", "비서");
        let o = dndr(
            &w,
            &[
                "schedule",
                "trigger",
                "--from",
                "웹훅 고객문의",
                "--card",
                &card.to_string(),
                "--",
                "새 문의를 확인한다",
            ],
            false,
        );
        assert!(!o.status.success(), "{}", text(&o));
        assert!(
            text(&o).contains("API 키가 설정된 경우에만"),
            "{}",
            text(&o)
        );
        assert!(fake_log(&w).is_empty(), "에이전트를 띄우지 않았다");
    }

    let _d = start(&w, true);
    let card = 1;

    let add = [
        "schedule",
        "add",
        "--card",
        "1",
        "--at",
        "+2s",
        "--model",
        "haiku",
        "--budget",
        "0.05",
        "--",
        "어제 일을 정리한다",
    ];
    let o = dndr(&w, &add, false);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("시작 기다림"), "{}", text(&o));
    assert!(text(&o).contains("`.claude/settings.json`"), "{}", text(&o));
    let deadline = Instant::now() + Duration::from_secs(30);
    let list = loop {
        let list = ok(&w, &["schedule", "list"]);
        if list.contains("준비 1 예약 1") && list.contains("시작 기다림(준비 1)") {
            break list;
        }
        assert!(
            Instant::now() < deadline,
            "시작 기다림이 오르지 않았다: {list}"
        );
        std::thread::sleep(Duration::from_millis(200));
    };
    assert!(list.contains("시작 기다림 1개"), "{list}");
    assert!(fake_log(&w).is_empty(), "스스로 시작하지 않았다");
    let o = ok(&w, &["schedule", "start", "1"]);
    assert!(o.contains("시작했습니다"), "{o}");
    let rows = wait_ledger(&w, "person", 1);
    let r = &rows[0];
    assert_eq!(r["outcome"], "completed", "{r}");
    assert_eq!(r["run"]["auth"], "login", "{r}");
    assert!(r["run"]["auth_env"].is_null(), "{r}");
    assert_eq!(r["run"]["cause_ref"], "예약 1에서 준비됨", "{r}");
    let shown = ok(&w, &["log", "show", &r["id"].to_string()]);
    assert!(
        shown.contains("일으킨 쪽   사람 (예약 1에서 준비됨)"),
        "{shown}"
    );
    assert!(shown.contains("인증       구독 로그인"), "{shown}");
    let o = dndr(&w, &["schedule", "start", "1"], false);
    assert!(!o.status.success(), "두 번 시작하지 않는다: {}", text(&o));
    let runs = fake_log(&w);
    assert_eq!(runs.len(), 1);
    assert_eq!(
        runs[0]["anthropic_api_key"], false,
        "구독 로그인이면 키를 넘기지 않는다"
    );
    assert!(
        has_args(&runs[0], &["--permission-mode", "dontAsk"]),
        "{}",
        runs[0]
    );
    assert!(
        has_args(&runs[0], &["--permission-prompts", "none"]),
        "{}",
        runs[0]
    );
    assert!(
        has_args(&runs[0], &["--max-budget-usd", "0.05"]),
        "{}",
        runs[0]
    );
    assert!(has_args(&runs[0], &["--model", "haiku"]), "{}", runs[0]);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let list = ok(&w, &["schedule", "list"]);
        if list.contains("(끝남)") && list.contains("completed") {
            assert!(!list.contains("시작 기다림 1개"), "{list}");
            break;
        }
        assert!(Instant::now() < deadline, "{list}");
        std::thread::sleep(Duration::from_millis(200));
    }

    let o = ok(
        &w,
        &[
            "schedule",
            "trigger",
            "--from",
            "웹훅 고객문의",
            "--card",
            &card.to_string(),
            "--",
            "새 문의를 확인한다",
        ],
    );
    assert!(o.contains("사람 없이 시작했습니다"), "{o}");
    let rows = wait_ledger(&w, "trigger", 1);
    assert_eq!(rows[0]["run"]["auth"], "api_key");
    assert_eq!(rows[0]["run"]["auth_env"], "ANTHROPIC_API_KEY");
    assert_eq!(rows[0]["requester"], "웹훅 고객문의");
    let runs = fake_log(&w);
    assert_eq!(runs[1]["anthropic_api_key"], true);

    let a = new_card(&w, "회원 가입 기획", "기획");
    let a_s = a.to_string();
    ok(&w, &["card", "move", &a_s, "진행", "--by", "김 기획"]);
    ok(&w, &["card", "check", &a_s, "1"]);
    ok(&w, &["card", "move", &a_s, "검토", "--by", "김 기획"]);
    let o = dndr(
        &w,
        &["card", "move", &a_s, "완료", "--by", "이 대표"],
        false,
    );
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("넘겼습니다"), "{}", text(&o));
    let rows = wait_ledger(&w, "handoff", 1);
    assert_eq!(rows[0]["requester"], "보드 규칙");
    let b = json(&w, &["card", "show", &(a + 1).to_string(), "--json"]);
    assert_eq!(b["role"], "개발", "{b}");
    assert_eq!(b["state"], "진행", "{b}");
    assert_eq!(b["node_id"], rows[0]["node_id"], "{b}");
    let runs = fake_log(&w);
    assert!(
        has_args(&runs[2], &["--permission-mode", "dontAsk"]),
        "{}",
        runs[2]
    );
    let sent = fake_messages(&w);
    let first = sent
        .iter()
        .find(|m| m.contains("===== 맡은 카드"))
        .expect("넘긴 메시지");
    assert!(
        first.contains("기획대로 만든 것이 시험을 통과한다"),
        "{first}"
    );
    assert!(first.contains("회원 가입 기획이(가) 끝났다"), "{first}");

    let b_n = (a + 1).to_string();
    let node_b = b["node_id"].to_string();
    let exe = env!("CARGO_BIN_EXE_dndr");
    let data = w.data.to_str().unwrap();
    ok(&w, &["card", "check", &b_n, "1"]);
    ok(
        &w,
        &[
            "card",
            "move",
            &b_n,
            "검토",
            "--by",
            &format!("노드 {node_b}"),
        ],
    );
    let done_by_boss = [
        exe,
        "--data-dir",
        data,
        "card",
        "move",
        &b_n,
        "완료",
        "--by",
        "이 대표",
    ];
    let o = ok(
        &w,
        &["session", "send", &node_b, "--", &fake_run(&done_by_boss)],
    );
    assert!(o.contains("FAKE_RUN 종료 1"), "{o}");
    assert!(o.contains(&format!("에이전트 턴(노드 {node_b})")), "{o}");
    let o = ok(
        &w,
        &[
            "session",
            "send",
            &node_b,
            "--",
            &fake_run(&[exe, "--data-dir", data]),
        ],
    );
    assert!(o.contains("웹 화면을 열지 않습니다"), "{o}");
    let c = ok(
        &w,
        &["node", "add", "--kind", "request", "--title", "남의 세션"],
    );
    let c = c.trim().to_string();
    ok(
        &w,
        &["session", "start", &c, "--cwd", w.repo.to_str().unwrap()],
    );
    let inner = fake_run(&done_by_boss);
    let nested = [exe, "--data-dir", data, "session", "send", &c, "--", &inner];
    let wait = [
        exe,
        "--data-dir",
        data,
        "session",
        "wait",
        "1",
        "--timeout",
        "60",
    ];
    let both = format!("{}\n{}", fake_run(&nested), fake_run(&wait));
    let o = ok(&w, &["session", "send", &node_b, "--", &both]);
    assert!(o.contains(&format!("그 줄기의 노드 {node_b}")), "{o}");
    assert!(
        o.contains(&format!("맡긴 일 1번: 노드 {c}에 맡겼습니다")),
        "{o}"
    );
    let card_b = json(&w, &["card", "show", &b_n, "--json"]);
    assert_eq!(card_b["state"], "검토", "{card_b}");
    let list = json(&w, &["log", "list", "--json"]);
    let nested_row = list
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["node_id"].as_i64() == c.parse::<i64>().ok())
        .expect("부른 세션의 대장 줄");
    let shown = ok(&w, &["log", "show", &nested_row["id"].to_string()]);
    assert!(
        shown.contains(&format!("노드 {node_b}의 에이전트 턴 안에서 보냄")),
        "{shown}"
    );
    let sched = [
        exe,
        "--data-dir",
        data,
        "schedule",
        "add",
        "--card",
        &b_n,
        "--at",
        "+1h",
        "--auth",
        "api_key",
        "--",
        "스스로 건 예약",
    ];
    let o = ok(&w, &["session", "send", &node_b, "--", &fake_run(&sched)]);
    assert!(o.contains("예약을 걸지 않습니다"), "{o}");
    let trig = [
        exe,
        "--data-dir",
        data,
        "schedule",
        "trigger",
        "--from",
        "나",
        "--card",
        &b_n,
        "--",
        "스스로",
    ];
    let o = ok(&w, &["session", "send", &node_b, "--", &fake_run(&trig)]);
    assert!(o.contains("트리거를 받지 않습니다"), "{o}");
    let list = ok(&w, &["schedule", "list"]);
    assert!(!list.contains("스스로 건 예약"), "{list}");
    let fake = w.fake.to_str().unwrap();
    let req = serde_json::json!({
        "cmd": "card_move", "number": a + 1, "to": "완료", "by": "이 대표"
    })
    .to_string();
    let o = ok(
        &w,
        &[
            "session",
            "send",
            &node_b,
            "--",
            &fake_run(&[fake, "--write-and-exit", data, &req]),
        ],
    );
    assert!(o.contains("FAKE_RUN 종료 0"), "{o}");
    std::thread::sleep(Duration::from_millis(1500));
    let card_b = json(&w, &["card", "show", &b_n, "--json"]);
    assert_eq!(
        card_b["state"], "검토",
        "한 줄 쓰고 끝난 요청이 완료로 옮겼다: {card_b}"
    );
    let d = new_card(&w, "남의 카드", "운영");
    let d_s = d.to_string();
    ok(&w, &["card", "move", &d_s, "진행", "--by", "김 운영"]);
    ok(&w, &["card", "check", &d_s, "1"]);
    ok(&w, &["card", "move", &d_s, "검토", "--by", "김 운영"]);
    let done_d = [
        exe,
        "--data-dir",
        data,
        "card",
        "move",
        &d_s,
        "완료",
        "--by",
        "이 대표",
    ];
    ok(
        &w,
        &[
            "schedule",
            "trigger",
            "--from",
            "웹훅 정리",
            "--card",
            &card.to_string(),
            "--",
            &fake_run(&done_d),
        ],
    );
    let rows = wait_ledger(&w, "trigger", 2);
    let row = rows
        .iter()
        .find(|r| r["run"]["cause_ref"] == "웹훅 정리")
        .expect("트리거 줄");
    let shown = ok(&w, &["log", "show", &row["id"].to_string()]);
    assert!(shown.contains("사람 없이 시작된 에이전트 턴"), "{shown}");
    let card_d = json(&w, &["card", "show", &d_s, "--json"]);
    assert_eq!(card_d["state"], "검토", "{card_d}");
    ok(&w, &["card", "move", &b_n, "완료", "--by", "이 대표"]);

    let p = ok(&w, &["personal"]);
    assert!(p.contains("말투"), "{p}");

    #[cfg(windows)]
    for (watch, path) in watches.iter().zip([&cred, &codex]) {
        assert!(
            !watch.opened(),
            "로그인 정보 파일이 열렸다: {}",
            path.display()
        );
        let _ = std::fs::read(path).unwrap();
        assert!(watch.opened(), "장치가 중간에 풀렸다: {}", path.display());
    }
    let mut seen = 0;
    for f in walk(&w.data).into_iter().chain(walk(&w.repo)) {
        let b = std::fs::read(&f).unwrap_or_default();
        let s = String::from_utf8_lossy(&b);
        for v in [CRED, CODEX_CRED, KEY_VALUE] {
            assert!(!s.contains(v), "{v}가 {}에 있다", f.display());
        }
        seen += 1;
    }
    assert!(seen > 5);
    assert!(
        walk(&w.data.join("transcripts"))
            .iter()
            .any(|p| p.extension().is_some_and(|x| x == "jsonl")),
        "사본이 없다"
    );
}

#[cfg(windows)]
mod oplock {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_IO_PENDING, GENERIC_READ, GetLastError, INVALID_HANDLE_VALUE,
        WAIT_OBJECT_0,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        OPEN_EXISTING,
    };
    use windows_sys::Win32::System::IO::{DeviceIoControl, OVERLAPPED};
    use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

    /// `CTL_CODE(FILE_DEVICE_FILE_SYSTEM, 0, METHOD_BUFFERED, FILE_ANY_ACCESS)`.
    const FSCTL_REQUEST_OPLOCK_LEVEL_1: u32 = 0x0009_0000;

    pub struct Watch {
        opened: Arc<AtomicBool>,
        stop: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl Watch {
        pub fn new(path: &Path) -> Watch {
            let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
            let (h, ev) = unsafe {
                let h = CreateFileW(
                    wide.as_ptr(),
                    GENERIC_READ,
                    FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    std::ptr::null_mut(),
                );
                assert!(h != INVALID_HANDLE_VALUE, "{}", path.display());
                let ev = CreateEventW(std::ptr::null(), 1, 0, std::ptr::null());
                assert!(!ev.is_null());
                (h as usize, ev as usize)
            };
            let mut ov: Box<OVERLAPPED> = Box::new(unsafe { std::mem::zeroed() });
            ov.hEvent = ev as _;
            let r = unsafe {
                DeviceIoControl(
                    h as _,
                    FSCTL_REQUEST_OPLOCK_LEVEL_1,
                    std::ptr::null(),
                    0,
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    &mut *ov,
                )
            };
            let e = unsafe { GetLastError() };
            assert!(
                r == 0 && e == ERROR_IO_PENDING,
                "oplock을 걸지 못했다({r}, {e}): {}",
                path.display()
            );
            let opened = Arc::new(AtomicBool::new(false));
            let stop = Arc::new(AtomicBool::new(false));
            let (o, s) = (Arc::clone(&opened), Arc::clone(&stop));
            let ov = Box::into_raw(ov) as usize;
            let thread = std::thread::spawn(move || {
                loop {
                    let w = unsafe { WaitForSingleObject(ev as _, 50) };
                    if w == WAIT_OBJECT_0 {
                        if !s.load(Ordering::SeqCst) {
                            o.store(true, Ordering::SeqCst);
                        }
                        break;
                    }
                    if s.load(Ordering::SeqCst) {
                        break;
                    }
                }
                unsafe {
                    CloseHandle(h as _);
                    WaitForSingleObject(ev as _, 1000);
                    CloseHandle(ev as _);
                }
                drop(unsafe { Box::from_raw(ov as *mut OVERLAPPED) });
            });
            Watch {
                opened,
                stop,
                thread: Some(thread),
            }
        }

        pub fn opened(&self) -> bool {
            std::thread::sleep(std::time::Duration::from_millis(120));
            self.opened.load(Ordering::SeqCst)
        }
    }

    impl Drop for Watch {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }
}

#[test]
fn 사람_없이_시작된_줄기의_검토_세션은_조건_체크가_거절된다() {
    let w = world();
    let _d = start(&w, true);
    ok(&w, &["connect", w.repo.to_str().unwrap()]);
    let n = new_card(&w, "검토 체크", "운영").to_string();
    ok(&w, &["card", "move", &n, "진행", "--by", "김 운영"]);
    ok(&w, &["card", "open", &n]);
    ok(&w, &["card", "check", &n, "1"]);
    ok(&w, &["card", "move", &n, "검토", "--by", "김 운영"]);
    let r = ok(&w, &["card", "review", &n, "--role", "비서"])
        .trim()
        .to_string();
    let exe = env!("CARGO_BIN_EXE_dndr");
    let data = w.data.to_str().unwrap();
    let undo = [exe, "--data-dir", data, "card", "check", &n, "1", "--undo"];
    let checked = || {
        json(&w, &["card", "show", &n, "--json"])["conditions"][0]["checked"]
            .as_bool()
            .unwrap()
    };
    ok(
        &w,
        &[
            "schedule",
            "trigger",
            "--from",
            "웹훅 검토",
            "--node",
            &r,
            "--",
            &fake_run(&undo),
        ],
    );
    let rows = wait_ledger(&w, "trigger", 1);
    let shown = ok(&w, &["log", "show", &rows[0]["id"].to_string()]);
    assert!(
        shown.contains(&format!("사람 없이 시작된 에이전트 턴(노드 {r})")),
        "{shown}"
    );
    assert!(
        shown.contains("사람이 시작한 줄기에서만 받습니다"),
        "{shown}"
    );
    assert!(checked(), "사람 없는 줄기의 검토 세션이 체크를 풀었다");
    let last_prompt = || {
        let last = fake_log(&w).last().unwrap().clone();
        let a: Vec<String> = last["args"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_str().unwrap().to_string())
            .collect();
        let i = a
            .iter()
            .position(|x| x == "--append-system-prompt-file")
            .unwrap();
        let p = std::fs::read_to_string(&a[i + 1]).unwrap();
        p[p.find("# Dendra 카드 기록").unwrap()..].to_string()
    };
    let last_note = || fake_messages(&w).last().cloned().unwrap_or_default();
    let unattended_prompt = last_prompt();
    let m = last_note();
    assert!(
        m.contains("이 턴에서는 완료 조건 체크와 완료로 옮기기를 Dendra가 거절한다"),
        "{m}"
    );
    assert!(
        m.contains("확인한 조건과 결과는 카드 기록에 적는다: "),
        "{m}"
    );
    assert!(
        m.contains(&format!("[\"card\", \"note\", \"{n}\", \"<검토 결과>\"]"))
            || m.contains(&format!("`dndr card note {n} <검토 결과>`")),
        "{m}"
    );
    let o = ok(&w, &["session", "send", &r, "--", &fake_run(&undo)]);
    assert!(o.contains("FAKE_RUN 종료 0"), "{o}");
    assert!(!checked(), "{o}");
    let p = last_prompt();
    assert!(
        p.contains("검토 세션도 직접 확인한 완료 조건을 체크할 수 있다"),
        "{p}"
    );
    assert_eq!(p, unattended_prompt);
    let m = last_note();
    assert!(!m.contains("사람 없이 시작되었다"), "{m}");
    let j = json(&w, &["role", "card", &n, "--json"]);
    assert_eq!(j["reviews"][0]["node"].to_string(), r, "{j}");
    assert_eq!(j["reviews"][0]["check"], true, "{j}");
    assert_eq!(j["reviews"][0]["why"], "사람이 시작한 턴에서만", "{j}");
}
