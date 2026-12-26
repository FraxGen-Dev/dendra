#[path = "../../dendra-core/src/scratch.rs"]
mod scratch;

use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;

const CRED: &str = "CRED-로그인-정보-c051-4e7b";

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
    cwd: PathBuf,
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

fn world() -> World {
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = TempRoot(
        PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("dendra 시험 한도 {}-{n}", std::process::id())),
    );
    let home = root.0.join(dendra_core::paths::native(r"홈 폴더\김 직원"));
    let claude = home.join(".claude");
    std::fs::create_dir_all(&claude).unwrap();
    std::fs::write(
        claude.join(".credentials.json"),
        format!("{{\"claudeAiOauth\":{{\"accessToken\":\"{CRED}\"}}}}"),
    )
    .unwrap();
    let bin = root.0.join(dendra_core::paths::native(r"가짜 도구\bin"));
    std::fs::create_dir_all(&bin).unwrap();
    let fake = bin.join(format!("claude{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(fake_claude(), &fake).unwrap();
    let cwd = root
        .0
        .join(dendra_core::paths::native(r"작업 폴더\서비스 가"));
    std::fs::create_dir_all(&cwd).unwrap();
    let data = root
        .0
        .join(dendra_core::paths::native(r"데이터 폴더\Dendra 자료"));
    World {
        _root: root,
        home,
        data,
        cwd,
        fake,
    }
}

fn env(c: &mut Command, w: &World) {
    c.env("USERPROFILE", &w.home)
        .env("HOME", &w.home)
        .env("DENDRA_USER_HOME", &w.home)
        .env("DENDRA_CLAUDE", &w.fake)
        .env("DENDRA_BROWSER", "none")
        .env(
            "FAKE_CLAUDE_LIMIT",
            r#"{"status":"allowed_warning","rateLimitType":"five_hour","unifiedWindows":{"five_hour":{"utilization":0.85,"resetsAt":4102444800,"status":"allowed_warning"},"seven_day":{"utilization":0.71,"resetsAt":4102444800,"status":"allowed"}},"overageStatus":"rejected","usageScopes":{"others":{"x":{"utilization":0.03}}}}"#,
        )
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("ANTHROPIC_AUTH_TOKEN")
        .env_remove("CLAUDE_CODE_OAUTH_TOKEN")
        .env_remove("CLAUDE_CODE_USE_BEDROCK")
        .env_remove("CLAUDE_CODE_USE_VERTEX")
        .env_remove("CLAUDE_CODE_USE_FOUNDRY")
        .env_remove("ANTHROPIC_PROFILE")
        .env_remove("ANTHROPIC_FEDERATION_RULE_ID");
}

fn dndr(w: &World, args: &[&str]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_dndr"));
    c.arg("--data-dir").arg(&w.data).args(args);
    env(&mut c, w);
    c.output().expect("dndr 실행")
}

fn ok(w: &World, args: &[&str]) -> String {
    let o = dndr(w, args);
    assert!(
        o.status.success(),
        "dndr {args:?}: {}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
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

#[test]
fn 가짜_에이전트가_낸_사건만으로_사용_한도가_보인다() {
    let w = world();
    let _d = start(&w);

    let st: Value = serde_json::from_str(&ok(&w, &["status", "--json"])).unwrap();
    assert_eq!(st["limits"], serde_json::json!([]), "{st}");
    assert!(!ok(&w, &["status"]).contains("사용 한도"));

    let id = ok(
        &w,
        &["node", "add", "--kind", "card", "--title", "한도 카드"],
    )
    .trim()
    .to_string();
    ok(
        &w,
        &["session", "start", &id, "--cwd", w.cwd.to_str().unwrap()],
    );
    let r: Value =
        serde_json::from_str(&ok(&w, &["session", "send", &id, "--json", "안녕"])).unwrap();
    assert_eq!(r["outcome"], "completed", "{r}");

    let st: Value = serde_json::from_str(&ok(&w, &["status", "--json"])).unwrap();
    let limits = st["limits"].as_array().unwrap();
    assert_eq!(limits.len(), 1, "{st}");
    let l = &limits[0];
    assert_eq!(l["provider"], "claude");
    assert_eq!(l["auth"], "login");
    assert_eq!(l["status"], "allowed_warning");
    let w5 = &l["windows"][0];
    assert_eq!(w5["name"], "five_hour");
    assert_eq!(w5["used_pct"], 85);
    assert_eq!(w5["resets_at"], 4102444800i64);
    assert_eq!(l["windows"][1]["name"], "seven_day");
    assert_eq!(l["windows"][1]["used_pct"], 71);
    assert!(!st.to_string().contains("overage"), "{st}");
    assert!(!st.to_string().contains("usageScopes"), "{st}");

    let text = ok(&w, &["status"]);
    let line = text
        .lines()
        .find(|l| l.starts_with("사용 한도"))
        .unwrap_or_else(|| panic!("{text}"));
    assert!(
        line.contains("Claude 구독 · 5시간 85% 높음 (") && line.contains("초기화) · 7일 71% ("),
        "{line}"
    );

    assert!(!text.contains(CRED));
    assert!(!st.to_string().contains(CRED));
    let log = std::fs::read_to_string(w.data.join("daemon.log")).unwrap_or_default();
    assert!(!log.contains(CRED));
}
