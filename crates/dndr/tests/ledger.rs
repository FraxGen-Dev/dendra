//! ```text
//! cargo build --workspace
//! cargo test -p dndr --test ledger -- --ignored --test-threads=1
//! ```

#[path = "../../dendra-core/src/scratch.rs"]
mod scratch;

use std::collections::BTreeMap;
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

fn fails(dir: &Path, args: &[&str]) -> String {
    let out = dndr(dir, args);
    assert!(
        !out.status.success(),
        "dndr {args:?}가 성공하면 안 됩니다: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn json(dir: &Path, args: &[&str]) -> Value {
    serde_json::from_str(&ok(dir, args)).expect("JSON 출력")
}

fn start(dir: &Path, appdata: Option<&Path>) -> Daemon {
    start_with_stderr(dir, appdata, Stdio::null())
}

fn start_with_stderr(dir: &Path, appdata: Option<&Path>, stderr: Stdio) -> Daemon {
    let mut c = Command::new(env!("CARGO_BIN_EXE_dndr"));
    c.envs([KO])
        .arg("--data-dir")
        .arg(dir)
        .args(["daemon", "run"])
        .stdout(Stdio::null())
        .stderr(stderr);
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

fn node_with_session(data: &Path, cwd: &Path, title: &str) -> String {
    let id = ok(data, &["node", "add", "--kind", "card", "--title", title])
        .trim()
        .to_string();
    ok(
        data,
        &["session", "start", &id, "--cwd", cwd.to_str().unwrap()],
    );
    id
}

fn os_user() -> String {
    dendra_core::proc::user_name().unwrap()
}

const NO_CLAUDE: &str = "DENDRA_CLAUDE";

#[test]
fn 대장은_데몬을_다시_켜도_남고_db에서_고치거나_지울_수_없다() {
    let root = temp_root("대장 재시작");
    let data = root
        .0
        .join(dendra_core::paths::native(r"회사 데이터\노드 저장소"));
    let cwd = root
        .0
        .join(dendra_core::paths::native(r"작업 폴더\서비스 가"));
    let appdata = root
        .0
        .join(dendra_core::paths::native(r"빈 AppData\Roaming"));
    std::fs::create_dir_all(&cwd).unwrap();
    std::fs::create_dir_all(&appdata).unwrap();

    let d = start(&data, Some(&appdata));
    let id = node_with_session(&data, &cwd, "대장 카드");
    let other = node_with_session(&data, &cwd, "다른 카드");
    let msg = "첫 요청: 줄바꿈\n과 \"따옴표\", C:\\경로 공백";
    let e = fails(&data, &["session", "send", &id, msg]);
    assert!(e.contains(NO_CLAUDE), "{e}");
    fails(&data, &["session", "send", &id, "둘째 요청"]);
    fails(&data, &["session", "send", &other, "다른 노드의 요청"]);
    let bare = ok(
        &data,
        &["node", "add", "--kind", "card", "--title", "세션 없음"],
    )
    .trim()
    .to_string();
    fails(&data, &["session", "send", &bare, "적히지 않음"]);

    let list = json(&data, &["log", "list", "--json"]);
    let rows = list.as_array().unwrap();
    assert_eq!(rows.len(), 3, "{list}");
    let e1 = json(&data, &["log", "show", "1", "--json"]);
    assert_eq!(e1["request"], msg);
    assert_eq!(e1["requester"], os_user().as_str());
    assert_eq!(e1["node_id"].as_i64(), id.parse().ok());
    assert!(e1["request_type"].is_null());
    assert_eq!(e1["outcome"], "not_started");
    assert_eq!(e1["is_error"], true);
    assert!(e1["turn_id"].is_null() && e1["usage"].is_null(), "{e1}");
    assert!(e1["wall_ms"].as_i64().unwrap() >= 0);
    assert_eq!(e1["files"].as_array().unwrap().len(), 0);
    assert!(
        e1["result_text"].as_str().unwrap().contains(NO_CLAUDE),
        "{e1}"
    );
    let mine = json(&data, &["log", "list", "--node", &other, "--json"]);
    assert_eq!(mine.as_array().unwrap().len(), 1);
    assert_eq!(mine[0]["request_preview"], "다른 노드의 요청");
    let last = dndr(&data, &["log", "list", "--limit", "1"]);
    assert!(last.status.success());
    assert!(
        String::from_utf8_lossy(&last.stderr).contains("전체 3줄"),
        "{}",
        String::from_utf8_lossy(&last.stderr)
    );
    let too_many = dndr(&data, &["log", "list", "--limit", "1001"]);
    assert_eq!(too_many.status.code(), Some(2));
    let e = String::from_utf8_lossy(&too_many.stderr);
    assert!(e.contains("1부터 1000까지") && e.contains("1 MiB"), "{e}");
    assert_eq!(
        dndr(&data, &["log", "list", "--limit", "0"]).status.code(),
        Some(2)
    );
    ok(&data, &["log", "list", "--limit", "1000"]);
    let text = ok(&data, &["log", "show", "1"]);
    assert!(
        text.contains("요청자") && text.contains("not_started"),
        "{text}"
    );
    ok(&data, &["log", "list"]);

    ok(&data, &["log", "type", "1", "문의"]);
    let e = fails(&data, &["log", "type", "1", "버그"]);
    assert!(e.contains("이미 유형이 있습니다"), "{e}");
    fails(&data, &["log", "type", "2", "  "]);
    fails(&data, &["log", "type", "99", "문의"]);
    assert_eq!(dndr(&data, &["log", "type", "1"]).status.code(), Some(2));
    ok(&data, &["log", "type", "3", "문의"]);
    let stats = json(&data, &["log", "stats", "--json"]);
    assert_eq!(
        stats,
        serde_json::json!([
            {"request_type": "문의", "count": 2},
            {"request_type": null, "count": 1}
        ])
    );
    let text = ok(&data, &["log", "stats"]);
    assert!(
        text.contains("(미분류)\t1") && text.contains("합계\t3"),
        "{text}"
    );
    assert!(
        text.contains("유형은 저절로 붙지 않습니다") && text.contains("dndr log type <id> <유형>"),
        "{text}"
    );

    let before = json(&data, &["log", "list", "--json"]);
    {
        let db = rusqlite::Connection::open(data.join("dendra.db")).unwrap();
        db.busy_timeout(Duration::from_secs(5)).unwrap();
        for sql in [
            "UPDATE ledger SET request = '바꿔치기' WHERE id = 1",
            "UPDATE ledger SET requester = '다른 사람'",
            "UPDATE ledger SET request_type = '버그' WHERE id = 1",
            "UPDATE ledger SET request_type = NULL WHERE id = 1",
            "DELETE FROM ledger WHERE id = 2",
            "DELETE FROM ledger",
            "INSERT OR REPLACE INTO ledger (id, requested_at, recorded_at, request, requester,
                 node_id, wall_ms, files, git_checked, outcome, is_error, result_text)
             VALUES (1, 'x', 'x', '바꿔치기', '누군가', 1, 0, '[]', 0, 'x', 0, '')",
        ] {
            let e = db.execute_batch(sql).expect_err(sql).to_string();
            assert!(e.contains("작업 대장은 추가만 합니다"), "{sql}: {e}");
        }
        for id in ["-1", "0"] {
            let sql = format!(
                "INSERT INTO ledger (id, requested_at, recorded_at, request, requester,
                     node_id, wall_ms, files, git_checked, outcome, is_error, result_text)
                 VALUES ({id}, 'x', 'x', '막는 줄', '누군가', 1, 0, '[]', 0, 'x', 0, '')"
            );
            let e = db.execute_batch(&sql).expect_err(&sql).to_string();
            assert!(e.contains("CHECK constraint"), "{sql}: {e}");
        }
        db.execute_batch("UPDATE ledger SET request_type = '버그' WHERE id = 2")
            .unwrap();
    }
    let after = json(&data, &["log", "list", "--json"]);
    assert_eq!(after[0], before[0]);
    assert_eq!(after[2], before[2]);
    assert_eq!(after[1]["request_type"], "버그");

    ok(&data, &["daemon", "stop"]);
    drop(d);
    let d = start(&data, Some(&appdata));
    assert_eq!(json(&data, &["log", "list", "--json"]), after);
    let e1_again = json(&data, &["log", "show", "1", "--json"]);
    assert_eq!(e1_again["request"], msg);
    assert_eq!(e1_again["request_type"], "문의");

    drop(d);
    let _d = start(&data, Some(&appdata));
    assert_eq!(json(&data, &["log", "list", "--json"]), after);
    fails(&data, &["session", "send", &id, "재시작 뒤 요청"]);
    let list = json(&data, &["log", "list", "--json"]);
    assert_eq!(list.as_array().unwrap().len(), 4);
    assert_eq!(list[3]["id"], 4);
    assert_eq!(list[3]["request_preview"], "재시작 뒤 요청");
}

#[test]
fn 외래_키가_깨진_사판_db로도_데몬이_뜨고_줄이_모두_남는다() {
    let root = temp_root("사판 db로 시작");
    let data = root
        .0
        .join(dendra_core::paths::native(r"회사 데이터\옛 판 저장소"));
    let cwd = root
        .0
        .join(dendra_core::paths::native(r"작업 폴더\서비스 나"));
    let appdata = root
        .0
        .join(dendra_core::paths::native(r"빈 AppData\Roaming"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&cwd).unwrap();
    std::fs::create_dir_all(&appdata).unwrap();
    let db = dendra_core::paths::db_path(&data);
    {
        let c = rusqlite::Connection::open(&db).unwrap();
        c.execute_batch(&format!(
            "{}
             INSERT INTO node (kind, title, created_at) VALUES ('card', '옛 카드', 'x');
             INSERT INTO turn (node_id, started_at) VALUES (1, 'x');
             PRAGMA foreign_keys = OFF;
             INSERT INTO ledger (requested_at, recorded_at, request, requester, node_id,
                 turn_id, wall_ms, files, git_checked, outcome, is_error, result_text)
             VALUES ('t1', 'r1', '고아 줄', '사용자', 999, 777, 5, '[]', 0, 'completed', 0, '');
             INSERT INTO ledger (requested_at, recorded_at, request, requester, node_id,
                 turn_id, wall_ms, files, git_checked, outcome, is_error, result_text)
             VALUES ('t2', 'r2', '보통 줄', '사용자', 1, 1, 5, '[]', 0, 'completed', 0, '');
             INSERT INTO ledger (id, requested_at, recorded_at, request, requester, node_id,
                 wall_ms, files, git_checked, outcome, is_error, result_text)
             VALUES (-1, 't3', 'r3', '막는 줄', '사용자', 1, 5, '[]', 0, 'x', 0, '');",
            dendra_core::store::schema_sql_through(4)
        ))
        .unwrap();
    }

    let log = root.0.join("데몬 stderr.txt");
    let d = start_with_stderr(
        &data,
        Some(&appdata),
        std::fs::File::create(&log).unwrap().into(),
    );
    let list = json(&data, &["log", "list", "--json"]);
    let rows: Vec<(i64, &str)> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["id"].as_i64().unwrap(),
                r["request_preview"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(rows, [(1, "고아 줄"), (2, "보통 줄"), (3, "막는 줄")]);
    let orphan = json(&data, &["log", "show", "1", "--json"]);
    assert_eq!(orphan["node_id"], 999);
    assert_eq!(orphan["turn_id"], 777);
    ok(&data, &["log", "type", "1", "문의"]);
    let id = node_with_session(&data, &cwd, "새 카드");
    fails(&data, &["session", "send", &id, "올린 뒤 요청"]);
    let list = json(&data, &["log", "list", "--json"]);
    assert_eq!(list.as_array().unwrap().len(), 4);
    assert_eq!(list[3]["id"], 4);
    ok(&data, &["daemon", "stop"]);
    drop(d);

    let text = std::fs::read_to_string(&log).unwrap();
    assert!(
        text.contains("ledger 줄 1개가 node에 없는 줄을 가리킨다(rowid 1)")
            && text.contains("ledger 줄 1개가 turn에 없는 줄을 가리킨다(rowid 1)"),
        "{text}"
    );
    let c = rusqlite::Connection::open(&db).unwrap();
    let v: i64 = c
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(v, dendra_core::store::SCHEMA_VERSION);
}

#[test]
#[ignore = "모델(haiku)을 부른다. cargo test -p dndr --test ledger -- --ignored"]
fn 모델_턴_도중에_데몬을_꺼도_그_send의_줄이_남는다() {
    use dendra_core::paths;
    use dendra_core::proto::{Request, Response};

    let root = temp_root("대장 데몬 끄기");
    let data = root
        .0
        .join(dendra_core::paths::native(r"회사 데이터\노드 저장소"));
    let cwd = root
        .0
        .join(dendra_core::paths::native(r"작업 폴더\서비스 가"));
    std::fs::create_dir_all(&cwd).unwrap();
    let d = start(&data, None);
    let id = node_with_session(&data, &cwd, "끄기 카드");
    let node_id: i64 = id.parse().unwrap();
    let pipe = paths::pipe_name(&paths::canonical_data_dir(&data).unwrap());

    let message = "1부터 300까지 한 줄에 하나씩 써.";
    let mut sender = Command::new(env!("CARGO_BIN_EXE_dndr"))
        .envs([KO])
        .arg("--data-dir")
        .arg(&data)
        .arg("--no-start")
        .args([
            "session", "send", &id, "--model", "haiku", "--tools", "", "--json", message,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        assert!(
            sender.try_wait().unwrap().is_none(),
            "끄기 전에 send가 끝났습니다"
        );
        if let Ok(Response::Session { info }) =
            dendra_core::ipc::request(&pipe, &Request::SessionShow { node_id })
            && info.turns.iter().any(|t| t.ended_at.is_none())
        {
            break;
        }
        assert!(Instant::now() < deadline, "턴이 시작되지 않았습니다");
        std::thread::sleep(Duration::from_millis(5));
    }
    ok(&data, &["daemon", "stop"]);
    drop(d);
    let out = sender.wait_with_output().unwrap();
    eprintln!(
        "send 종료 코드 {:?}: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );

    let _d = start(&data, None);
    let rows = json(&data, &["log", "list", "--json"]);
    assert_eq!(rows.as_array().unwrap().len(), 1, "{rows}");
    let e = json(&data, &["log", "show", "1", "--json"]);
    eprintln!("대장 1: {e}");
    assert_eq!(e["request"], message);
    assert_eq!(e["outcome"], "stopped");
    assert_eq!(e["is_error"], true);
    assert!(e["turn_id"].as_i64().is_some(), "{e}");
    let s = json(&data, &["session", "show", &id, "--json"]);
    assert_eq!(s["turns"][0]["outcome"], "stopped");
}

fn contents(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if e.file_name() == ".git" {
                continue;
            }
            if p.is_dir() {
                walk(base, &p, out);
            } else {
                let rel = p.strip_prefix(base).unwrap().to_string_lossy().into_owned();
                out.insert(rel, std::fs::read(&p).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

fn actual_changes(
    before: &BTreeMap<String, Vec<u8>>,
    after: &BTreeMap<String, Vec<u8>>,
) -> Vec<String> {
    let mut v: Vec<String> = before
        .keys()
        .chain(after.keys())
        .filter(|k| before.get(*k) != after.get(*k))
        .cloned()
        .collect();
    v.sort();
    v.dedup();
    v
}

fn git(dir: &Path, args: &[&str]) {
    let st = Command::new("git")
        .args(["-c", "user.name=시험", "-c", "user.email=t@example.com"])
        .args(["-c", "core.autocrlf=false", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(st.success(), "git {args:?}");
}

fn edit_turn(data: &Path, node: &str, cwd: &Path, message: &str) -> (Value, Vec<String>) {
    let before = contents(cwd);
    let out = dndr(
        data,
        &[
            "session",
            "send",
            node,
            "--model",
            "haiku",
            "--tools",
            "Read,Write",
            "--allowed-tools",
            "Read",
            "--allowed-tools",
            "Write",
            "--json",
            message,
        ],
    );
    assert!(
        out.status.success(),
        "send 실패 {:?}: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    let r: Value = serde_json::from_slice(&out.stdout).unwrap();
    eprintln!("턴: {} (${})", r["text"], r["cost_usd"]);
    let actual = actual_changes(&before, &contents(cwd));
    let id = r["ledger_id"].as_i64().expect("ledger_id").to_string();
    let e = json(data, &["log", "show", &id, "--json"]);
    eprintln!("대장 {id}: 파일 {}", e["files"]);
    eprintln!("실제로 바뀐 파일: {actual:?}");

    assert_eq!(e["request"], message);
    assert_eq!(e["requester"], os_user().as_str());
    assert_eq!(e["node_id"].as_i64(), node.parse().ok());
    assert!(e["request_type"].is_null());
    assert!(e["duration_ms"].as_i64().unwrap() > 0, "{e}");
    let u = &e["usage"];
    let total: i64 = [
        "input_tokens",
        "output_tokens",
        "cache_creation_input_tokens",
        "cache_read_input_tokens",
    ]
    .iter()
    .map(|k| u[*k].as_i64().unwrap())
    .sum();
    assert!(u["output_tokens"].as_i64().unwrap() > 0 && total > 0, "{e}");
    assert_eq!(e["outcome"], "completed");
    assert_eq!(e["is_error"], false);
    assert_eq!(e["turn_id"], r["turn_id"]);
    assert_eq!(e["session_id"], r["session_id"]);
    let list = json(data, &["log", "list", "--node", node, "--json"]);
    let row = list
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == e["id"])
        .unwrap();
    assert_eq!(row["tokens"].as_i64(), Some(total));

    let mut listed: Vec<String> = e["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap().to_string())
        .collect();
    listed.sort();
    assert_eq!(listed, actual, "대장 {e}");
    (e, actual)
}

#[test]
#[ignore = "모델(haiku)을 부른다. cargo test -p dndr --test ledger -- --ignored"]
fn 모델_파일을_고친_턴의_건드린_파일이_실제_변경과_맞는다() {
    let root = temp_root("대장 건드린 파일");
    let data = root
        .0
        .join(dendra_core::paths::native(r"회사 데이터\노드 저장소"));
    let repo = root
        .0
        .join(dendra_core::paths::native(r"작업 폴더\서비스 가"));
    let plain = root
        .0
        .join(dendra_core::paths::native(r"작업 폴더\깃 없는 폴더"));
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(&plain).unwrap();
    std::fs::write(repo.join("기존 파일.txt"), "원래\n").unwrap();
    std::fs::write(repo.join("그대로 둘 파일.txt"), "그대로\n").unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "처음"]);
    std::fs::write(repo.join("기존 파일.txt"), "턴 전에 고침\n").unwrap();
    std::fs::write(repo.join("손대지 않을 새 파일.txt"), "그대로\n").unwrap();

    let d = start(&data, None);
    let a = node_with_session(&data, &repo, "깃 카드");
    let cwd = json(&data, &["session", "show", &a, "--json"])["node"]["cwd"]
        .as_str()
        .unwrap()
        .to_string();
    let message = format!(
        "다음 두 가지만 해. 1) Write 도구로 {cwd}\\메모\\새 파일.txt 에 '사과' 한 줄을 써. \
         2) Read 도구로 {cwd}\\기존 파일.txt 를 읽은 뒤 Write 도구로 그 파일 내용을 '배' 한 줄로 바꿔. \
         다른 파일은 건드리지 마. 끝나면 '끝'이라고만 답해."
    );
    let (e, actual) = edit_turn(&data, &a, &repo, &message);
    assert_eq!(actual, [r"기존 파일.txt", r"메모\새 파일.txt"]);
    assert_eq!(e["git_checked"], true);
    for f in e["files"].as_array().unwrap() {
        assert_eq!(f["tool"], true, "{f}");
        assert_eq!(f["git"], true, "{f}");
    }

    let b = node_with_session(&data, &plain, "깃 없는 카드");
    let cwd = json(&data, &["session", "show", &b, "--json"])["node"]["cwd"]
        .as_str()
        .unwrap()
        .to_string();
    let message = format!(
        "Write 도구로 {cwd}\\결과 메모.txt 에 '포도' 한 줄을 써. 다른 일은 하지 마. 끝나면 '끝'이라고만 답해."
    );
    let (e2, actual) = edit_turn(&data, &b, &plain, &message);
    assert_eq!(actual, ["결과 메모.txt"]);
    assert_eq!(e2["git_checked"], false);
    assert_eq!(e2["files"][0]["tool"], true);
    assert_eq!(e2["files"][0]["git"], false);

    let all = json(&data, &["log", "list", "--json"]);
    assert_eq!(all.as_array().unwrap().len(), 2);
    ok(&data, &["daemon", "stop"]);
    drop(d);
    let _d = start(&data, None);
    assert_eq!(json(&data, &["log", "list", "--json"]), all);
    let id = e["id"].to_string();
    assert_eq!(json(&data, &["log", "show", &id, "--json"]), e);
    eprintln!("{}", ok(&data, &["log", "show", &id]));
}
