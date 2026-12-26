//! ```text
//! cargo build --workspace
//! cargo test -p dndr --test restore -- --ignored --test-threads=1 --nocapture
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

fn send(data: &Path, id: &str, message: &str) -> Value {
    let r = json(
        data,
        &[
            "session", "send", id, "--model", "haiku", "--tools", "", "--json", message,
        ],
    );
    assert_eq!(r["outcome"], "completed", "{r}");
    assert_eq!(r["is_error"], false, "{r}");
    eprintln!(
        "노드 {id}: {:?} → {} (${})",
        message, r["text"], r["cost_usd"]
    );
    r
}

const LIST: &str = "지금까지 기억한 단어를 쉼표로 나열만 해.";

fn snapshot(data: &Path, ids: &[&str]) -> (String, Vec<Value>) {
    let nodes = ok(data, &["node", "list", "--json"]);
    let sessions = ids
        .iter()
        .map(|id| {
            let mut s = json(data, &["session", "show", id, "--json"]);
            assert!(s["running_pid"].is_null(), "{s}");
            s.as_object_mut().unwrap().remove("running_pid");
            s
        })
        .collect();
    (nodes, sessions)
}

#[test]
#[ignore = "모델(haiku)을 부른다. cargo test -p dndr --test restore -- --ignored"]
fn 모델_데몬을_재시작해도_트리와_각_노드의_대화가_남는다() {
    let root = temp_root("재시작 복원");
    let data = root
        .0
        .join(dendra_core::paths::native(r"회사 데이터\노드 저장소"));
    let cwd = root
        .0
        .join(dendra_core::paths::native(r"작업 폴더\서비스 가"));
    std::fs::create_dir_all(&cwd).unwrap();
    let mut d = start(&data);

    let parent = ok(
        &data,
        &["node", "add", "--kind", "feature", "--title", "부모 기능"],
    )
    .trim()
    .to_string();
    ok(
        &data,
        &["session", "start", &parent, "--cwd", cwd.to_str().unwrap()],
    );
    send(
        &data,
        &parent,
        "기억할 단어는 '사과'다. '알겠다'라고만 답해.",
    );
    let fork = |title: &str| {
        ok(&data, &["session", "fork", &parent, "--title", title])
            .trim()
            .to_string()
    };
    let a = fork("자식 가");
    let b = fork("자식 나");
    send(
        &data,
        &a,
        "두 번째 단어 '포도'도 기억해. '알겠다'라고만 답해.",
    );
    send(
        &data,
        &b,
        "두 번째 단어 '수박'도 기억해. '알겠다'라고만 답해.",
    );

    let ids = [parent.as_str(), a.as_str(), b.as_str()];
    let before = snapshot(&data, &ids);
    let tree = ok(&data, &["node", "list"]);
    eprintln!("재시작 전 트리:\n{tree}");
    assert_eq!(
        tree.lines().collect::<Vec<_>>(),
        vec![
            format!("{parent} feature 부모 기능"),
            format!("  {a} feature 자식 가"),
            format!("  {b} feature 자식 나"),
        ]
    );

    assert!(ok(&data, &["daemon", "stop"]).contains("껐습니다"));
    assert!(
        d.0.try_wait().unwrap().is_some(),
        "stop 뒤 데몬이 살아 있다"
    );
    drop(d);
    d = start(&data);
    assert_eq!(
        snapshot(&data, &ids),
        before,
        "정상 종료 뒤 트리가 달라졌다"
    );
    assert_eq!(ok(&data, &["node", "list"]), tree);

    d.0.kill().unwrap();
    d.0.wait().unwrap();
    drop(d);
    let _d = start(&data);
    assert_eq!(
        snapshot(&data, &ids),
        before,
        "강제 종료 뒤 트리가 달라졌다"
    );

    let ask = |id: &str| {
        let s = json(&data, &["session", "show", id, "--json"]);
        let r = send(&data, id, LIST);
        assert_eq!(r["session_id"], s["node"]["native_session_id"], "{r}");
        r["text"].as_str().unwrap().to_string()
    };
    let t = ask(&parent);
    assert!(
        t.contains("사과") && !t.contains("포도") && !t.contains("수박"),
        "부모: {t}"
    );
    let t = ask(&a);
    assert!(
        t.contains("사과") && t.contains("포도") && !t.contains("수박"),
        "자식 가: {t}"
    );
    let t = ask(&b);
    assert!(
        t.contains("사과") && t.contains("수박") && !t.contains("포도"),
        "자식 나: {t}"
    );

    for id in ids {
        let s = json(&data, &["session", "show", id, "--json"]);
        assert_eq!(s["turns"].as_array().unwrap().len(), 2, "{s}");
    }
    assert_eq!(ok(&data, &["node", "list"]), tree);
}

// ---------------------------------------------------------------------------

use dendra_core::adapter::claude;

fn original(sid: &str, cwd: &Path) -> Option<PathBuf> {
    let root = claude::projects_dir().unwrap();
    let cwd = dendra_core::paths::final_path(cwd).unwrap();
    claude::find_transcript(&root, sid, &cwd)
        .unwrap()
        .found
        .map(|rel| root.join(rel))
}

fn claude_settings() -> Option<Vec<u8>> {
    let p = claude::projects_dir()
        .unwrap()
        .parent()
        .unwrap()
        .join("settings.json");
    std::fs::read(p).ok()
}

fn move_into(src: &Path, to: &Path) -> PathBuf {
    std::fs::create_dir_all(to).unwrap();
    let dst = to.join(src.file_name().unwrap());
    std::fs::rename(src, &dst).unwrap();
    dst
}

fn move_out_transcript(orig: &Path, to: &Path) {
    move_into(orig, to);
    let side = orig.with_extension("");
    if side.is_dir() {
        eprintln!("같은 이름의 폴더도 옮긴다: {}", side.display());
        move_into(&side, to);
    } else {
        eprintln!("같은 이름의 폴더는 없다: {}", side.display());
    }
}

fn resume_without_dendra(sid: &str, cwd: &Path) -> Output {
    use std::io::Write;
    let mut c = Command::new(claude::resolve_exe().unwrap());
    c.args(["-p", "--resume", sid, "--model", "haiku", "--tools", ""])
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, _) in std::env::vars_os() {
        if k.to_str().is_some_and(claude::is_parent_session_var) {
            c.env_remove(&k);
        }
    }
    let mut child = c.spawn().expect("claude 실행");
    child
        .stdin
        .take()
        .unwrap()
        .write_all("기억한 단어를 말해.".as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    eprintln!(
        "대조군(Dendra 없이 resume {sid}): 종료 {:?}\n  표준 출력: {}\n  표준 오류: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).trim(),
        String::from_utf8_lossy(&out.stderr).trim()
    );
    out
}

fn notices(r: &Value) -> Vec<String> {
    r["notices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_str().unwrap().to_string())
        .collect()
}

fn copy_of(data: &Path, sid: &str) -> PathBuf {
    data.join(dendra_core::paths::native(r"transcripts\claude"))
        .join(format!("{sid}.jsonl"))
}

#[test]
#[ignore = "모델(haiku)을 부른다. cargo test -p dndr --test restore -- --ignored"]
fn 모델_원본_대화_기록이_지워진_세션도_사본으로_재개한다() {
    let settings = claude_settings();
    let root = temp_root("기록 사본");
    let data = root
        .0
        .join(dendra_core::paths::native(r"회사 데이터\노드 저장소"));
    let cwd = root
        .0
        .join(dendra_core::paths::native(r"작업 폴더\서비스 가"));
    let moved = root.0.join("옮긴 원본");
    std::fs::create_dir_all(&cwd).unwrap();
    let _d = start(&data);
    let id = ok(
        &data,
        &["node", "add", "--kind", "card", "--title", "기록 카드"],
    )
    .trim()
    .to_string();
    ok(
        &data,
        &["session", "start", &id, "--cwd", cwd.to_str().unwrap()],
    );

    let r = send(&data, &id, "기억할 단어는 '사과'다. '알겠다'라고만 답해.");
    assert!(notices(&r).is_empty(), "{r}");
    let sid = r["session_id"].as_str().unwrap().to_string();
    let orig = original(&sid, &cwd).expect("원본 대화 기록");
    let copy = copy_of(&data, &sid);
    assert_eq!(std::fs::read(&copy).unwrap(), std::fs::read(&orig).unwrap());
    eprintln!("원본 {}\n사본 {}", orig.display(), copy.display());

    move_out_transcript(&orig, &moved);
    assert_eq!(original(&sid, &cwd), None);

    let out = resume_without_dendra(&sid, &cwd);
    assert!(!out.status.success(), "원본이 없는데 재개됐다");
    assert_eq!(original(&sid, &cwd), None, "대조군이 대화 기록을 만들었다");

    let r = send(&data, &id, LIST);
    let t = r["text"].as_str().unwrap();
    assert!(t.contains("사과"), "재개: {t}");
    let n = notices(&r);
    assert!(
        n.iter().any(|m| m.contains("되돌렸") && m.contains(&sid)),
        "{n:?}"
    );
    assert_eq!(original(&sid, &cwd), Some(orig.clone()));
    let moved_len = std::fs::metadata(moved.join(orig.file_name().unwrap()))
        .unwrap()
        .len();
    let now = std::fs::read(&orig).unwrap();
    assert!(now.len() as u64 > moved_len);
    assert_eq!(std::fs::read(&copy).unwrap(), now);

    let r = send(&data, &id, LIST);
    assert!(r["text"].as_str().unwrap().contains("사과"), "{r}");
    assert!(notices(&r).is_empty(), "{r}");

    assert_eq!(claude_settings(), settings, "Claude Code 설정이 바뀌었다");
}

#[test]
#[ignore = "모델(haiku)을 부른다. cargo test -p dndr --test restore -- --ignored"]
fn 모델_부모_원본이_없어도_자식의_첫_send가_fork_지점까지_기억한다() {
    let settings = claude_settings();
    let root = temp_root("기록 사본 fork");
    let unique = root
        .0
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .rsplit(' ')
        .next()
        .unwrap()
        .to_string();
    let data = root
        .0
        .join(dendra_core::paths::native(r"회사 데이터\노드 저장소"));
    let cwd = root
        .0
        .join(dendra_core::paths::native(r"작업 폴더\서비스 나"));
    let moved = root.0.join("옮긴 원본");
    std::fs::create_dir_all(&cwd).unwrap();
    let _d = start(&data);
    let parent = ok(
        &data,
        &["node", "add", "--kind", "feature", "--title", "부모 기능"],
    )
    .trim()
    .to_string();
    ok(
        &data,
        &["session", "start", &parent, "--cwd", cwd.to_str().unwrap()],
    );
    let r = send(
        &data,
        &parent,
        "기억할 단어는 '사과'다. '알겠다'라고만 답해.",
    );
    let psid = r["session_id"].as_str().unwrap().to_string();
    let child = ok(&data, &["session", "fork", &parent, "--title", "자식 기능"])
        .trim()
        .to_string();
    send(
        &data,
        &parent,
        "두 번째 단어 '배'도 기억해. '알겠다'라고만 답해.",
    );
    let orig = original(&psid, &cwd).expect("부모 원본");
    assert_eq!(
        std::fs::read(copy_of(&data, &psid)).unwrap(),
        std::fs::read(&orig).unwrap()
    );

    let folder = orig.parent().unwrap().to_path_buf();
    let fname = folder.file_name().unwrap().to_str().unwrap().to_string();
    assert!(fname.contains(&unique), "이 시험의 폴더가 아니다: {fname}");
    eprintln!("옮기는 프로젝트 폴더: {fname}");
    let moved_folder = move_into(&folder, &moved);
    assert!(!folder.exists());

    let out = resume_without_dendra(&psid, &cwd);
    assert!(!out.status.success(), "부모 원본이 없는데 재개됐다");
    assert_eq!(original(&psid, &cwd), None);
    if folder.exists() {
        eprintln!("대조군이 프로젝트 폴더를 다시 만들었다. 다시 옮긴다.");
        std::fs::rename(&folder, moved.join("대조군이 만든 폴더")).unwrap();
    }
    assert!(!folder.exists());

    let r = send(&data, &child, LIST);
    let t = r["text"].as_str().unwrap();
    assert!(t.contains("사과") && !t.contains("배"), "자식: {t}");
    let n = notices(&r);
    assert!(
        n.iter().any(|m| m.contains("되돌렸") && m.contains(&psid)),
        "{n:?}"
    );
    assert_eq!(original(&psid, &cwd), Some(orig.clone()));
    let csid = r["session_id"].as_str().unwrap().to_string();
    assert_ne!(csid, psid);
    let corig = original(&csid, &cwd).expect("자식 원본");
    assert_eq!(
        std::fs::read(copy_of(&data, &csid)).unwrap(),
        std::fs::read(&corig).unwrap()
    );
    assert_eq!(
        std::fs::read(&orig).unwrap(),
        std::fs::read(moved_folder.join(orig.file_name().unwrap())).unwrap()
    );

    let r = send(&data, &parent, LIST);
    let t = r["text"].as_str().unwrap();
    assert!(t.contains("사과") && t.contains("배"), "부모: {t}");
    assert!(notices(&r).is_empty(), "{r}");

    assert_eq!(claude_settings(), settings, "Claude Code 설정이 바뀌었다");
}
