#[path = "../../dendra-core/src/scratch.rs"]
mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

struct TempRoot(PathBuf);

impl Drop for TempRoot {
    fn drop(&mut self) {
        crate::scratch::clean(&self.0);
    }
}

struct Stopper(PathBuf, PathBuf);

impl Drop for Stopper {
    fn drop(&mut self) {
        let _ = dndr(&self.0, &self.1, &["--no-start", "daemon", "stop"]);
    }
}

fn dndr(data: &Path, home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dndr"))
        .arg("--data-dir")
        .arg(data)
        .args(args)
        .env("DENDRA_USER_HOME", home)
        .output()
        .expect("dndr 실행")
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

const CRED: &str = "CRED-MARKER-개인-1234567890abcdef";

#[test]
fn 목록과_옮기기와_승인과_빼기가_명령으로_돈다() {
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = TempRoot(
        std::env::temp_dir().join(format!("dendra 시험 개인 설정 {}-{n}", std::process::id())),
    );
    let home = root.0.join(dendra_core::paths::native(r"홈 폴더\김 직원"));
    let data = root
        .0
        .join(dendra_core::paths::native(r"데이터 폴더\Dendra 자료"));
    let c = home.join(".claude");
    std::fs::create_dir_all(&c).unwrap();
    std::fs::write(
        c.join("CLAUDE.md"),
        "# 말투\n- 짧게 쓴다.\n# 커밋\n- 한 줄.\n",
    )
    .unwrap();
    std::fs::write(
        c.join("settings.json"),
        r#"{"permissions": {"allow": ["Bash(git status)", "Bash(export DB=postgres://u:pw-REVIEW-6@h/db)"]}}"#,
    )
    .unwrap();
    std::fs::write(c.join(".credentials.json"), format!("{{\"t\":\"{CRED}\"}}")).unwrap();
    std::fs::write(
        home.join(".claude.json"),
        r#"{"mcpServers": {"메모": {"command": "memo.exe", "env": {"API_TOKEN": "secret-value-xyz"}}}}"#,
    )
    .unwrap();
    let _stop = Stopper(data.clone(), home.clone());

    let o = dndr(&data, &home, &["personal", "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let key = |v: &serde_json::Value, place: &str, id: &str| {
        v["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["where"] == place && r["id"] == id)
            .unwrap_or_else(|| panic!("{id}: {v}"))["key"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let rule = key(&v, "global", "claude:rule:CLAUDE.md#말투");
    let mcp = key(&v, "global", "claude:mcp:메모");
    let by_title = |v: &serde_json::Value, title: &str| {
        v["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["where"] == "global" && r["title"] == title)
            .unwrap_or_else(|| panic!("{title}: {v}"))["key"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let perm = by_title(&v, "allow: Bash(git status)");
    by_title(&v, "allow: Bash(export DB=postgres://u:****@h/db)");
    assert!(!String::from_utf8_lossy(&o.stdout).contains("pw-REVIEW-6"));
    let o = dndr(&data, &home, &["personal"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("postgres://u:****@h/db"), "{}", text(&o));
    assert!(!text(&o).contains("pw-REVIEW-6"), "{}", text(&o));

    let o = dndr(&data, &home, &["personal", "copy", &perm]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("권한"), "{}", text(&o));

    let o = dndr(&data, &home, &["personal", "copy", &rule, &mcp]);
    assert!(o.status.success(), "{}", text(&o));
    let out = text(&o);
    assert!(out.contains("옮김 규칙 말투"), "{out}");
    assert!(out.contains("승인 대기 1번"), "{out}");

    let o = dndr(&data, &home, &["personal", "approve", "1"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    let o = dndr(&data, &home, &["personal", "approve", "1", "--by", "대표"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("수락 1번 MCP"), "{}", text(&o));

    let o = dndr(&data, &home, &["personal", "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let d_rule = key(&v, "dendra", "claude:rule:CLAUDE.md#말투");
    let o = dndr(&data, &home, &["personal", "off", &d_rule]);
    assert!(o.status.success(), "{}", text(&o));
    let o = dndr(&data, &home, &["personal"]);
    let out = text(&o);
    assert!(out.contains("뺌"), "{out}");
    assert!(out.contains("옮길 수 없음"), "{out}");

    let mut all = out.clone();
    for e in walk(&data) {
        all.push_str(&String::from_utf8_lossy(
            &std::fs::read(e).unwrap_or_default(),
        ));
    }
    assert!(!all.contains(CRED));
    assert!(!all.contains("secret-value-xyz"));
    assert!(!all.contains("pw-REVIEW-6"));
    assert!(
        std::fs::read_to_string(c.join("CLAUDE.md"))
            .unwrap()
            .contains("짧게 쓴다")
    );
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else if p.extension().is_some_and(|x| x == "json" || x == "md") {
            out.push(p);
        }
    }
    out
}
