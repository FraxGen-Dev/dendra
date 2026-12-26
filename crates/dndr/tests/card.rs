//! ```text
//! cargo build --workspace
//! cargo test -p dndr --test card -- --ignored --test-threads=1 --nocapture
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

fn last_message(repo: &Path) -> String {
    git(repo, &["log", "-1", "--format=%s"]).trim().to_string()
}

fn last_files(repo: &Path) -> Vec<String> {
    git(repo, &["show", "--name-only", "--format=", "HEAD"])
        .lines()
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

fn commits(repo: &Path) -> usize {
    git(repo, &["rev-list", "--count", "HEAD"])
        .trim()
        .parse()
        .unwrap()
}

#[test]
fn 카드를_만들고_흐름대로_옮기고_손으로_고친_카드도_읽는다() {
    let root = temp_root("카드 명령");
    let data = root
        .0
        .join(dendra_core::paths::native(r"데몬 데이터\노드 저장소"));
    let appdata = root
        .0
        .join(dendra_core::paths::native(r"빈 AppData\Roaming"));
    std::fs::create_dir_all(&appdata).unwrap();
    let repo = knowledge_repo(&root.0);
    let not_git = root
        .0
        .join(dendra_core::paths::native(r"그냥 폴더\깃 아님"));
    std::fs::create_dir_all(&not_git).unwrap();

    let d = start(&data, Some(&appdata));

    let e = fails(&data, &["card", "list"]);
    assert!(e.contains("dndr connect"), "{e}");
    assert!(json(&data, &["status", "--json"])["knowledge"].is_null());
    let e = fails(&data, &["connect", not_git.to_str().unwrap()]);
    assert!(e.contains(".git이 없습니다"), "{e}");
    let out = ok(&data, &["connect", repo.to_str().unwrap()]);
    assert!(
        out.contains(&dendra_core::paths::native(r"회사 자료\지식 저장소")),
        "{out}"
    );
    let shown = json(&data, &["status", "--json"])["knowledge"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        shown
            .trim()
            .ends_with(&dendra_core::paths::native(r"회사 자료\지식 저장소")),
        "{shown}"
    );
    assert!(
        json(&data, &["card", "list", "--json"])
            .as_array()
            .unwrap()
            .is_empty()
    );

    std::fs::write(
        repo.join(dendra_core::paths::native(r"company\profile.md")),
        "고치는 중\r\n",
    )
    .unwrap();
    std::fs::write(repo.join("스테이징한 메모.md"), "메모\r\n").unwrap();
    git(&repo, &["add", "스테이징한 메모.md"]);
    let status = git(&repo, &["status", "--porcelain"]);
    let base = commits(&repo);

    let ch = json(
        &data,
        &[
            "card",
            "new",
            "--title",
            "결제 오류: 환불이 두 번",
            "--service",
            "결제",
            "--feature",
            "환불",
            "--role",
            "개발",
            "--condition",
            "환불이 한 번만 된다",
            "--condition",
            "시험이 있다",
            "--requester",
            "김 대표",
            "--json",
        ],
    );
    assert!(ch["commit_error"].is_null(), "{ch}");
    let file1 = ch["cards"][0]["file"].as_str().unwrap().to_string();
    assert_eq!(file1, "board/cards/001-결제-오류-환불이-두-번.md");
    assert!(repo.join(&file1).is_file());
    assert_eq!(commits(&repo), base + 1);
    assert_eq!(last_message(&repo), "카드 001: 만들기");
    assert_eq!(last_files(&repo), std::slice::from_ref(&file1));
    assert_eq!(git(&repo, &["status", "--porcelain"]), status);

    let ch = json(
        &data,
        &[
            "card",
            "new",
            "--title",
            "조건 없는 카드",
            "--service",
            "결제",
            "--json",
        ],
    );
    assert_eq!(ch["cards"][0]["number"], 2);
    assert_eq!(ch["cards"][0]["requester"], "시험 사용자");
    let file2 = ch["cards"][0]["file"].as_str().unwrap().to_string();
    assert_eq!(dndr(&data, &["card", "new"]).status.code(), Some(2));
    assert_eq!(dndr(&data, &["card", "show", "가"]).status.code(), Some(2));
    fails(&data, &["card", "show", "99"]);

    let n = commits(&repo);
    let refuse = |args: &[&str], want: &str| {
        let mut a = vec!["card", "move"];
        a.extend_from_slice(args);
        let e = fails(&data, &a);
        assert!(e.contains(want), "{a:?}: {want:?} 기대, 실제: {e}");
    };
    refuse(&["2", "진행"], "완료 조건이 없어");
    refuse(&["1", "종료"], "종료는 사람이 고르지 않습니다");
    refuse(&["1", "막힘"], "기다리는지 적어야");
    refuse(&["1", "취소", "--by", "김 대표"], "사유가 필요합니다");
    refuse(
        &["1", "취소", "--reason", "필요 없음"],
        "승인한 쪽이 필요합니다",
    );
    assert_eq!(commits(&repo), n);

    let node = ok(&data, &["card", "open", "1"]).trim().to_string();
    assert_eq!(
        last_message(&repo),
        format!("카드 001: 노드 {node} 세션 연결")
    );
    let nodes = json(&data, &["node", "list", "--json"]);
    let n_json = nodes
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"].as_i64().map(|i| i.to_string()).as_deref() == Some(node.as_str()))
        .unwrap()
        .clone();
    assert_eq!(n_json["kind"], "card");
    assert_eq!(n_json["title"], "카드 001 결제 오류: 환불이 두 번");
    assert!(n_json["native_session_id"].is_string());
    assert!(
        n_json["cwd"]
            .as_str()
            .unwrap()
            .ends_with(&dendra_core::paths::native(r"회사 자료\지식 저장소")),
        "{n_json}"
    );
    let card = json(&data, &["card", "show", "1", "--json"]);
    assert_eq!(card["node_id"].to_string(), node);
    assert_eq!(card["workers"][0], format!("노드 {node}"));
    let n = commits(&repo);
    assert_eq!(ok(&data, &["card", "open", "1"]).trim(), node);
    assert_eq!(commits(&repo), n);
    let e = fails(
        &data,
        &["card", "open", "1", "--cwd", not_git.to_str().unwrap()],
    );
    assert!(e.contains("작업 폴더가 다릅니다"), "{e}");
    assert_eq!(commits(&repo), n);

    ok(&data, &["card", "move", "1", "진행"]);
    assert_eq!(last_message(&repo), "카드 001: 대기 → 진행");
    refuse(&["1", "검토"], "2개 중 2개가 체크되지 않아");
    ok(&data, &["card", "check", "1", "1"]);
    ok(&data, &["card", "check", "1", "2"]);
    ok(&data, &["card", "check", "1", "2", "--undo"]);
    refuse(&["1", "검토"], "2개 중 1개가 체크되지 않아");
    ok(&data, &["card", "check", "1", "2"]);
    ok(&data, &["card", "move", "1", "검토"]);
    refuse(&["1", "완료"], "확인한 쪽이 필요합니다");
    refuse(
        &["1", "완료", "--by", &format!("노드 {node}")],
        "작업한 쪽이라 완료를 확인할 수 없습니다",
    );
    refuse(&["1", "완료", "--by", "노드 999"], "노드 999이 없습니다");
    let reviewer = ok(
        &data,
        &["node", "add", "--kind", "card", "--title", "검토 세션"],
    )
    .trim()
    .to_string();
    ok(
        &data,
        &[
            "card",
            "move",
            "1",
            "완료",
            "--by",
            &format!("노드 {reviewer}"),
        ],
    );
    let card = json(&data, &["card", "show", "1", "--json"]);
    assert_eq!(card["state"], "완료");
    let log = card["log"].as_array().unwrap();
    assert!(
        log.last().unwrap().as_str().unwrap().contains(&format!(
            "상태 검토 → 완료. 확인: 노드 {reviewer}(작업한 쪽 노드 {node})."
        )),
        "{log:?}"
    );
    refuse(&["1", "진행"], "닫힌 카드는 다시 열지 않습니다");
    fails(&data, &["card", "open", "1"]);
    assert_eq!(git(&repo, &["status", "--porcelain"]), status);

    let hand = "\u{feff}# 002 손으로 고친 카드\r\n\r\n덧붙인 설명.\r\n- 상태: 진행 (손으로 옮김)\r\n\
                - 요청자: 김 대표\r\n* 서비스/기능: 결제\r\n\r\n## 완료 조건\r\n- [X] 첫째\r\n\
                - [ ] 둘째\r\n\r\n## 기록\r\n- 2026-12-13: 손으로 고쳤다.\r\n";
    std::fs::write(repo.join(&file2), hand).unwrap();
    std::fs::write(
        repo.join(dendra_core::paths::native(r"board\cards\003-손 카드.md")),
        "# 003 손 카드\n- 요청자: 박\n## 완료 조건\n- [ ] 가\n",
    )
    .unwrap();
    let list = json(&data, &["card", "list", "--json"]);
    let cards = list.as_array().unwrap();
    assert_eq!(cards.len(), 3);
    let c2 = &cards[1];
    assert_eq!(c2["title"], "손으로 고친 카드");
    assert_eq!(c2["state"], "진행");
    assert_eq!(c2["service"], "결제");
    assert!(c2["feature"].is_null());
    assert!(c2["role"].is_null());
    assert_eq!(c2["requester"], "김 대표");
    assert_eq!(c2["conditions"][0]["checked"], true);
    assert_eq!(c2["conditions"][1]["text"], "둘째");
    assert!(cards[2]["state"].is_null());
    let text = ok(&data, &["card", "list"]);
    assert!(
        text.contains("002 [진행] 손으로 고친 카드  서비스 결제  조건 1/2"),
        "{text}"
    );
    assert!(text.contains("003 [?] 손 카드"), "{text}");
    let st = json(&data, &["card", "list", "--state", "진행", "--json"]);
    assert_eq!(st.as_array().unwrap().len(), 1);
    fails(&data, &["card", "list", "--state", "모름"]);
    ok(&data, &["card", "check", "2", "2"]);
    ok(&data, &["card", "move", "2", "검토", "--by", "이 개발"]);
    let after = std::fs::read_to_string(repo.join(&file2)).unwrap();
    assert!(
        after.starts_with(
            "\u{feff}# 002 손으로 고친 카드\r\n\r\n덧붙인 설명.\r\n- 상태: 검토 (손으로 옮김)\r\n"
        ),
        "{after}"
    );
    assert!(
        after.contains("* 서비스/기능: 결제\r\n- 작업한 쪽: 이 개발\r\n\r\n## 완료 조건"),
        "{after}"
    );
    assert!(
        after.contains("- 2026-12-13: 손으로 고쳤다.\r\n- ")
            && after.ends_with("상태 진행 → 검토. 작업한 쪽 이 개발.\r\n"),
        "{after}"
    );
    assert!(!after.replace("\r\n", "").contains('\n'), "LF가 섞였다");
    assert_eq!(last_files(&repo), std::slice::from_ref(&file2));

    let pc = std::fs::read_to_string(data.join("board-sync").join("pc")).unwrap();
    std::fs::write(
        repo.join(dendra_core::paths::native(r"board\cards\003-손 카드.md")),
        format!(
            "# 003 손 카드\n- 요청자: 박\n- 상태: 대기\n- 노드: 999@{}\n## 완료 조건\n- [ ] 가\n",
            pc.trim()
        ),
    )
    .unwrap();
    let e = fails(&data, &["card", "open", "3"]);
    assert!(e.contains("노드 999가 이 Dendra 데이터에 없습니다"), "{e}");

    let before = commits(&repo);
    let out = ok(&data, &["svc", "end", "결제", "--by", "김 대표"]);
    assert!(out.contains("열린 카드 1개가 종료됩니다"), "{out}");
    assert!(out.contains("002 [검토]"), "{out}");
    assert!(out.contains("--yes"), "{out}");
    assert_eq!(commits(&repo), before);
    assert_eq!(
        json(&data, &["card", "show", "2", "--json"])["state"],
        "검토"
    );
    let out = ok(&data, &["svc", "end", "결제", "--by", "김 대표", "--yes"]);
    assert!(out.contains("overview.md"), "{out}");
    assert_eq!(
        last_message(&repo),
        "카드 002: 서비스 결제 종료를 따라 종료"
    );
    let c2 = json(&data, &["card", "show", "2", "--json"]);
    assert_eq!(c2["state"], "종료");
    assert!(
        c2["log"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .as_str()
            .unwrap()
            .contains(
                "상태 검토 → 종료. 서비스 결제의 종료를 따랐다. 원래 상태 검토. 승인: 김 대표."
            ),
        "{c2}"
    );
    assert_eq!(
        json(&data, &["card", "show", "1", "--json"])["state"],
        "완료"
    );
    assert_eq!(
        dndr(&data, &["svc", "end", "결제"]).status.code(),
        Some(2),
        "--by 없이"
    );
    let out = ok(&data, &["svc", "end", "결제", "--by", "김 대표", "--yes"]);
    assert!(out.contains("열린 카드가 없습니다"), "{out}");

    ok(&data, &["daemon", "stop"]);
    drop(d);
    let _d = start(&data, Some(&appdata));
    assert_eq!(
        json(&data, &["status", "--json"])["knowledge"]
            .as_str()
            .unwrap()
            .to_string(),
        shown
    );
    assert_eq!(
        json(&data, &["card", "list", "--json"])
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert!(
        json(&data, &["log", "list", "--json"])
            .as_array()
            .unwrap()
            .is_empty()
    );
    let end_status = git(&repo, &["status", "--porcelain"]);
    let before: Vec<&str> = status.lines().collect();
    let extra: Vec<&str> = end_status.lines().filter(|l| !before.contains(l)).collect();
    assert!(
        before.iter().all(|l| end_status.lines().any(|e| e == *l)),
        "{end_status}"
    );
    assert_eq!(extra.len(), 1, "{end_status}");
    assert!(
        extra[0].starts_with("??") && extra[0].contains("003-손 카드.md"),
        "{end_status}"
    );
}

fn send(data: &Path, id: &str, message: &str) -> Value {
    let r = json(
        data,
        &[
            "session", "send", id, "--model", "haiku", "--tools", "", "--json", message,
        ],
    );
    assert_eq!(r["outcome"], "completed", "{r}");
    eprintln!(
        "노드 {id}: {message:?} → {} (${})",
        r["text"], r["cost_usd"]
    );
    r
}

#[test]
#[ignore = "모델(haiku)을 부른다. cargo test -p dndr --test card -- --ignored"]
fn 모델_카드에서_세션을_열고_fork한다() {
    let root = temp_root("카드 세션 fork");
    let data = root
        .0
        .join(dendra_core::paths::native(r"데몬 데이터\노드 저장소"));
    let repo = knowledge_repo(&root.0);
    let _d = start(&data, None);
    ok(&data, &["connect", repo.to_str().unwrap()]);
    ok(
        &data,
        &[
            "card",
            "new",
            "--title",
            "fork 시험 카드",
            "--condition",
            "자식이 단어를 기억한다",
        ],
    );
    let node = ok(&data, &["card", "open", "1"]).trim().to_string();

    send(&data, &node, "기억할 단어는 '사과'다. '알겠다'라고만 답해.");
    assert_eq!(
        json(&data, &["card", "show", "1", "--json"])["state"],
        "진행"
    );
    let child = ok(
        &data,
        &["session", "fork", &node, "--title", "카드 001 갈래"],
    )
    .trim()
    .to_string();
    let r = send(&data, &child, "기억한 단어를 하나만 답해.");
    let t = r["text"].as_str().unwrap();
    assert!(t.contains("사과"), "자식: {t}");
    let c = json(&data, &["session", "show", &child, "--json"]);
    assert_eq!(c["node"]["parent_id"].to_string(), node);
    assert!(c["node"]["fork_point"].is_string());
    assert!(c["running_pid"].is_null());

    ok(&data, &["card", "check", "1", "1"]);
    ok(&data, &["card", "move", "1", "검토"]);
    let e = fails(
        &data,
        &[
            "card",
            "move",
            "1",
            "완료",
            "--by",
            &format!("노드 {child}"),
        ],
    );
    assert!(e.contains("fork한 세션이라"), "{e}");
    ok(&data, &["card", "move", "1", "완료", "--by", "김 대표"]);
    assert_eq!(
        json(&data, &["card", "show", "1", "--json"])["state"],
        "완료"
    );
    let ledger = json(&data, &["log", "list", "--json"]);
    let nodes: Vec<String> = ledger
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["node_id"].to_string())
        .collect();
    assert_eq!(nodes, [node, child]);
}
