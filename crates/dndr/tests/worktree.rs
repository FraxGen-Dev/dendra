//! ```text
//! cargo build --workspace
//! cargo test -p dndr --test worktree -- --ignored --test-threads=1 --nocapture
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

fn run_ok(dir: &Path, args: &[&str]) -> (String, String) {
    let out = dndr(dir, args);
    assert!(
        out.status.success(),
        "dndr {args:?} 실패 {:?}: {}",
        out.status.code(),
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
        .args([
            "-c",
            "user.name=시험 사용자",
            "-c",
            "user.email=t@example.invalid",
        ])
        .args(["-c", "commit.gpgsign=false"])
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

fn service_repo(root: &Path) -> PathBuf {
    let repo = root.join(dendra_core::paths::native(r"코드 저장소\결제 서비스"));
    std::fs::create_dir_all(repo.join("소스")).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(
        repo.join(dendra_core::paths::native(r"소스\결제.txt")),
        "처음\n",
    )
    .unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "처음"]);
    std::fs::write(
        repo.join(dendra_core::paths::native(r"소스\환불.txt")),
        "둘째\n",
    )
    .unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "둘째"]);
    std::fs::write(
        repo.join(dendra_core::paths::native(r".git\info\exclude")),
        ".env\ntarget/\n",
    )
    .unwrap();
    repo
}

fn commits(repo: &Path) -> usize {
    git(repo, &["rev-list", "--count", "HEAD"])
        .trim()
        .parse()
        .unwrap()
}

fn branches(repo: &Path) -> Vec<String> {
    git(repo, &["branch", "--format=%(refname:short)"])
        .lines()
        .map(str::to_string)
        .collect()
}

fn node(data: &Path, id: &Value) -> Value {
    let nodes = json(data, &["node", "list", "--json"]);
    nodes
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == *id)
        .cloned()
        .unwrap_or_else(|| panic!("노드 {id} 없음"))
}

fn card(data: &Path, n: &str) -> Value {
    json(data, &["card", "show", n, "--json"])
}

fn last_log(c: &Value) -> String {
    c["log"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .as_str()
        .unwrap()
        .to_string()
}

fn same(a: &str, b: &Path) -> bool {
    let f = |p: &Path| dendra_core::paths::final_path(p).unwrap();
    f(Path::new(a)) == f(b)
}

#[test]
fn 카드마다_worktree에서_일하고_닫히면_정리한다() {
    let root = temp_root("카드별 worktree");
    let data = root
        .0
        .join(dendra_core::paths::native(r"데몬 데이터\노드 저장소"));
    let appdata = root
        .0
        .join(dendra_core::paths::native(r"빈 AppData\Roaming"));
    std::fs::create_dir_all(&appdata).unwrap();
    let know = knowledge_repo(&root.0);
    let repo = service_repo(&root.0);
    let human = root
        .0
        .join(dendra_core::paths::native(r"사람 작업\기능 폴더"));
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "human-feature",
            human.to_str().unwrap(),
            "main",
        ],
    );
    std::fs::write(human.join("스테이지.txt"), "사람\n").unwrap();
    git(&human, &["add", "스테이지.txt"]);
    let human_moved = root
        .0
        .join(dendra_core::paths::native(r"옮긴 사람 작업\기능 폴더"));
    std::fs::create_dir_all(human_moved.parent().unwrap()).unwrap();
    std::fs::rename(&human, &human_moved).unwrap();
    let d = start(&data, Some(&appdata));
    ok(&data, &["connect", know.to_str().unwrap()]);
    let worktrees = dendra_core::paths::final_path(&data)
        .unwrap()
        .join(dendra_core::paths::native(r"worktrees\결제"));

    let plain = root
        .0
        .join(dendra_core::paths::native(r"그냥 폴더\깃 아님"));
    std::fs::create_dir_all(&plain).unwrap();
    let e = fails(&data, &["svc", "add", "결제", plain.to_str().unwrap()]);
    assert!(e.contains("git 작업 트리가 아닙니다"), "{e}");
    let e = fails(&data, &["svc", "add", "결제", r"C:\없는 폴더\저장소"]);
    assert!(e.contains("저장소 폴더가 없습니다"), "{e}");
    let e = fails(&data, &["svc", "add", "결/제", repo.to_str().unwrap()]);
    assert!(e.contains("'/'"), "{e}");
    let out = ok(
        &data,
        &["svc", "add", "결제", repo.join("소스").to_str().unwrap()],
    );
    assert!(
        out.contains(&dendra_core::paths::native(r"코드 저장소\결제 서비스")),
        "{out}"
    );
    let list = json(&data, &["svc", "list", "--json"]);
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["name"], "결제");
    assert!(same(list[0]["repo"].as_str().unwrap(), &repo));
    let out = ok(&data, &["svc", "list"]);
    assert!(out.starts_with("결제  "), "{out}");

    let new = |title: &str, service: Option<&str>| {
        let mut a = vec!["card", "new", "--title", title, "--condition", "된다"];
        if let Some(s) = service {
            a.extend(["--service", s]);
        }
        ok(&data, &a);
    };
    new("환불 두 번", Some("결제")); // 1
    new("Refund twice 영어", Some("결제")); // 2
    new("서비스 없는 카드", None); // 3
    new("배송 카드", Some("배송"));
    new("손으로 지울 카드", Some("결제")); // 5

    let (_, err) = run_ok(&data, &["card", "move", "1", "진행"]);
    assert!(err.contains("worktree를 만들었다"), "{err}");
    let wt1 = worktrees.join("001-환불-두-번");
    assert!(
        wt1.join(dendra_core::paths::native(r"소스\결제.txt"))
            .is_file()
    );
    assert!(branches(&repo).contains(&"dendra/001".to_string()));
    assert_eq!(
        git(&wt1, &["rev-parse", "HEAD"]),
        git(&repo, &["rev-parse", "main"]),
        "부모 브랜치(main)에서 갈라졌다"
    );
    let c1 = card(&data, "1");
    let n1 = c1["node_id"].clone();
    assert!(n1.is_i64(), "{c1}");
    assert!(last_log(&c1).contains("worktree를 만들었다"), "{c1}");
    assert!(
        c1["workers"].as_array().unwrap().is_empty(),
        "세션 전에는 작업한 쪽이 아니다"
    );
    let nd = node(&data, &n1);
    assert!(same(nd["worktree"].as_str().unwrap(), &wt1), "{nd}");
    assert!(nd["cwd"].is_null(), "{nd}");
    let id1 = ok(&data, &["card", "open", "1"]).trim().to_string();
    assert_eq!(id1, n1.to_string());
    let nd = node(&data, &n1);
    assert!(same(nd["cwd"].as_str().unwrap(), &wt1), "{nd}");
    assert_eq!(nd["cwd"], nd["worktree"]);
    let e = fails(
        &data,
        &["card", "open", "1", "--cwd", know.to_str().unwrap()],
    );
    assert!(e.contains("그 안의 폴더여야"), "{e}");

    let (out, err) = run_ok(&data, &["card", "open", "2"]);
    let id2 = out.trim().to_string();
    assert!(err.contains("worktree를 만들었다"), "{err}");
    assert!(err.contains("worktree "), "{err}");
    let wt2 = worktrees.join("002-Refund-twice-영어");
    let nd2 = node(&data, &serde_json::from_str(&id2).unwrap());
    assert!(same(nd2["cwd"].as_str().unwrap(), &wt2), "{nd2}");
    assert!(same(nd2["worktree"].as_str().unwrap(), &wt2), "{nd2}");
    assert_eq!(
        git(&wt2, &["symbolic-ref", "--short", "HEAD"]).trim(),
        "dendra/002-refund-twice"
    );
    assert_eq!(card(&data, "2")["state"], "대기");

    let id3 = ok(&data, &["card", "open", "3"]).trim().to_string();
    let nd3 = node(&data, &serde_json::from_str(&id3).unwrap());
    assert!(same(nd3["cwd"].as_str().unwrap(), &know), "{nd3}");
    assert!(nd3["worktree"].is_null());
    new("밖에서 열 카드", Some("결제")); // 6
    let e = fails(
        &data,
        &["card", "open", "6", "--cwd", know.to_str().unwrap()],
    );
    assert!(e.contains("그 안의 폴더여야"), "{e}");
    let c6 = card(&data, "6");
    assert!(c6["node_id"].is_i64(), "{c6}");
    assert!(last_log(&c6).contains("worktree를 만들었다"), "{c6}");
    let id6 = ok(&data, &["card", "open", "6"]).trim().to_string();
    assert_eq!(id6, c6["node_id"].to_string());

    let (_, err) = run_ok(&data, &["card", "move", "4", "진행"]);
    assert!(err.contains("코드 저장소가 이어져 있지 않아"), "{err}");
    assert!(card(&data, "4")["node_id"].is_null());

    std::thread::scope(|sc| {
        for (wt, who) in [(&wt1, "가"), (&wt2, "나")] {
            sc.spawn(move || {
                for i in 0..30 {
                    std::fs::write(
                        wt.join(dendra_core::paths::native(r"소스\결제.txt")),
                        format!("{who} {i}\n"),
                    )
                    .unwrap();
                    std::fs::write(wt.join(format!("{who} 메모 {i}.txt")), who).unwrap();
                }
            });
        }
    });
    let status = |dir: &Path| {
        let mut v: Vec<String> = git(
            dir,
            &["status", "--porcelain", "-z", "--untracked-files=all"],
        )
        .split('\0')
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect();
        v.sort();
        v
    };
    let want = |who: &str| {
        let mut v: Vec<String> = (0..30).map(|i| format!("?? {who} 메모 {i}.txt")).collect();
        v.push(" M 소스/결제.txt".into());
        v.sort();
        v
    };
    assert_eq!(status(&wt1), want("가"));
    assert_eq!(status(&wt2), want("나"));
    assert!(status(&repo).is_empty(), "원래 작업 트리는 그대로다");
    assert_eq!(
        std::fs::read_to_string(wt1.join(dendra_core::paths::native(r"소스\결제.txt"))).unwrap(),
        "가 29\n"
    );
    assert_eq!(
        std::fs::read_to_string(wt2.join(dendra_core::paths::native(r"소스\결제.txt"))).unwrap(),
        "나 29\n"
    );
    assert_eq!(
        std::fs::read_to_string(repo.join(dendra_core::paths::native(r"소스\결제.txt"))).unwrap(),
        "처음\n"
    );

    git(&wt2, &["checkout", "--", "."]);
    git(&wt2, &["clean", "-fdq"]);
    std::fs::write(wt2.join(".env"), "KEY=1\n").unwrap();
    std::fs::create_dir_all(wt2.join(dendra_core::paths::native(r"target\debug 결과"))).unwrap();
    std::fs::write(
        wt2.join(dendra_core::paths::native(r"target\debug 결과\앱.exe")),
        "bin",
    )
    .unwrap();
    ok(&data, &["card", "check", "2", "1"]);
    let before = commits(&know);
    let (_, err) = run_ok(&data, &["card", "move", "2", "진행"]);
    assert!(!err.contains("worktree"), "{err}");
    assert_eq!(commits(&know), before + 1);
    let e = fails(&data, &["card", "move", "2", "검토", "--by", "node:"]);
    assert!(e.contains("노드 번호가 없거나"), "{e}");
    ok(&data, &["card", "move", "2", "검토"]);
    let (_, err) = run_ok(&data, &["card", "move", "2", "완료", "--by", "김 대표"]);
    assert!(err.contains("worktree를 지웠다"), "{err}");
    assert!(!wt2.exists());
    let kept = dendra_core::paths::final_path(&data)
        .unwrap()
        .join(dendra_core::paths::native(
            r"worktrees-보관\결제\002-Refund-twice-영어",
        ));
    assert!(kept.join(".env").is_file(), "{err}");
    assert!(
        kept.join(dendra_core::paths::native(r"target\debug 결과\앱.exe"))
            .is_file()
    );
    assert!(err.contains("무시 파일 2개(.env, target/)"), "{err}");
    assert!(err.contains("worktrees-보관"), "{err}");
    assert!(!branches(&repo).contains(&"dendra/002-refund-twice".to_string()));
    let c2 = card(&data, "2");
    assert_eq!(c2["state"], "완료");
    assert!(last_log(&c2).contains("worktree를 지웠다"), "{c2}");
    assert!(last_log(&c2).contains("worktrees-보관"), "{c2}");
    assert!(node(&data, &c2["node_id"])["worktree"].is_null());

    let (_, err) = run_ok(
        &data,
        &[
            "card",
            "move",
            "1",
            "취소",
            "--reason",
            "필요 없음",
            "--by",
            "김 대표",
        ],
    );
    assert!(err.contains("worktree를 지우지 않고 남겼다"), "{err}");
    assert!(err.contains("커밋하지 않은 변경 31개"), "{err}");
    assert!(wt1.join("가 메모 0.txt").is_file());
    assert!(last_log(&card(&data, "1")).contains("커밋하지 않은 변경 31개"));
    git(&wt1, &["add", "-A"]);
    git(&wt1, &["commit", "-q", "-m", "가의 일"]);
    let main_before = git(&repo, &["rev-parse", "main"]);
    let (_, err) = run_ok(&data, &["card", "cleanup", "1"]);
    assert!(err.contains("main에 없는 커밋 1개"), "{err}");
    assert!(wt1.is_dir());
    assert!(branches(&repo).contains(&"dendra/001".to_string()));
    assert_eq!(git(&repo, &["rev-parse", "main"]), main_before);
    git(&repo, &["merge", "-q", "--ff-only", "dendra/001"]);
    let (_, err) = run_ok(&data, &["card", "cleanup", "1"]);
    assert!(err.contains("worktree를 지웠다"), "{err}");
    assert!(!wt1.exists());
    assert!(!branches(&repo).contains(&"dendra/001".to_string()));
    let e = fails(&data, &["card", "cleanup", "1"]);
    assert!(e.contains("worktree가 없습니다"), "{e}");
    let e = fails(&data, &["card", "cleanup", "5"]);
    assert!(e.contains("닫히지 않았습니다"), "{e}");

    ok(&data, &["card", "open", "5"]);
    let wt5 = worktrees.join("005-손으로-지울-카드");
    std::fs::write(wt5.join("커밋할 것.txt"), "남는다\n").unwrap();
    git(&wt5, &["add", "-A"]);
    git(&wt5, &["commit", "-q", "-m", "5의 일"]);
    if cfg!(windows) {
        assert!(std::fs::rename(&wt5, root.0.join("옮긴 작업 폴더")).is_err());
        Command::new("cmd.exe")
            .args(["/d", "/c", "rmdir", "/s", "/q"])
            .arg(&wt5)
            .output()
            .unwrap();
        let left: Vec<_> = std::fs::read_dir(&wt5)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, [".git"]);
    } else {
        std::fs::remove_dir_all(&wt5).unwrap();
    }
    let (_, err) = run_ok(&data, &["card", "open", "5"]);
    assert!(err.contains("다시 만들었다"), "{err}");
    assert!(
        wt5.join("커밋할 것.txt").is_file(),
        "브랜치의 커밋은 남는다"
    );

    let moved = root
        .0
        .join(dendra_core::paths::native(r"옮긴 곳\결제 서비스"));
    std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
    std::fs::rename(&repo, &moved).unwrap();
    let e = fails(&data, &["card", "open", "5"]);
    assert!(e.contains("dndr svc add 결제"), "{e}");
    let (_, err) = run_ok(&data, &["svc", "add", "결제", moved.to_str().unwrap()]);
    assert!(err.contains("다시 이었습니다"), "{err}");
    assert_eq!(
        git(&wt5, &["rev-parse", "--abbrev-ref", "HEAD"]).trim(),
        "dendra/005"
    );
    ok(&data, &["card", "open", "5"]);
    let repo = moved;

    let before = commits(&know);
    let out = ok(&data, &["svc", "end", "결제", "--by", "김 대표"]);
    assert!(out.contains("005 [대기]"), "{out}");
    assert!(out.contains("--yes"), "{out}");
    assert_eq!(commits(&know), before);
    assert!(wt5.is_dir());
    let (_, err) = run_ok(&data, &["svc", "end", "결제", "--by", "김 대표", "--yes"]);
    assert!(
        err.contains("dendra/005") && err.contains("남겼다"),
        "{err}"
    );
    assert_eq!(card(&data, "5")["state"], "종료");
    assert!(wt5.is_dir());
    git(&wt5, &["reset", "-q", "--hard", "main"]);
    let (_, err) = run_ok(&data, &["card", "cleanup", "5"]);
    assert!(err.contains("worktree를 지웠다"), "{err}");
    assert_eq!(branches(&repo), ["human-feature", "main"]);
    let list = git(&repo, &["worktree", "list", "--porcelain"]);
    assert_eq!(
        list.lines().filter(|l| l.starts_with("worktree ")).count(),
        2,
        "{list}"
    );
    assert!(list.contains("branch refs/heads/human-feature"), "{list}");
    git(
        &repo,
        &["worktree", "repair", human_moved.to_str().unwrap()],
    );
    assert_eq!(
        git(&human_moved, &["diff", "--cached", "--name-only"]).trim(),
        "스테이지.txt"
    );

    let hook = know.join(dendra_core::paths::native(r".git\hooks\pre-commit"));
    std::fs::write(&hook, "#!/bin/sh\necho hook blocked >&2\nexit 1\n").unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let e = fails(&data, &["card", "check", "4", "1"]);
    assert!(e.contains("커밋하지 못했습니다: git commit 실패"), "{e}");
    assert!(e.contains("\n바뀐 파일은 그대로 있습니다"), "{e}");
    assert!(!e.contains("   "), "빈칸 덩어리: {e:?}");
    assert_eq!(git(&know, &["diff", "--cached", "--name-only"]), "");
    std::fs::remove_file(&hook).unwrap();

    ok(&data, &["daemon", "stop"]);
    drop(d);
    let _d = start(&data, Some(&appdata));
    let list = json(&data, &["svc", "list", "--json"]);
    assert!(same(list[0]["repo"].as_str().unwrap(), &repo));
    assert!(
        json(&data, &["log", "list", "--json"])
            .as_array()
            .unwrap()
            .is_empty()
    );
}

fn send_write(data: &Path, id: &str, message: &str) -> Value {
    let r = json(
        data,
        &[
            "session",
            "send",
            id,
            "--model",
            "haiku",
            "--tools",
            "Write",
            "--allowed-tools",
            "Write",
            "--json",
            message,
        ],
    );
    assert_eq!(r["outcome"], "completed", "{r}");
    eprintln!("노드 {id}: → {} (${})", r["text"], r["cost_usd"]);
    r
}

#[test]
#[ignore = "모델(haiku)을 부른다. cargo test -p dndr --test worktree -- --ignored"]
fn 모델_두_카드_세션이_각자의_worktree에서_파일을_쓴다() {
    let root = temp_root("worktree 모델");
    let data = root
        .0
        .join(dendra_core::paths::native(r"데몬 데이터\노드 저장소"));
    let know = knowledge_repo(&root.0);
    let repo = service_repo(&root.0);
    let _d = start(&data, None);
    ok(&data, &["connect", know.to_str().unwrap()]);
    ok(&data, &["svc", "add", "결제", repo.to_str().unwrap()]);
    for t in ["가 카드", "나 카드"] {
        ok(
            &data,
            &[
                "card",
                "new",
                "--title",
                t,
                "--service",
                "결제",
                "--condition",
                "된다",
            ],
        );
    }
    let a = ok(&data, &["card", "open", "1"]).trim().to_string();
    let b = ok(&data, &["card", "open", "2"]).trim().to_string();
    let worktrees = dendra_core::paths::final_path(&data)
        .unwrap()
        .join(dendra_core::paths::native(r"worktrees\결제"));
    let (wa, wb) = (worktrees.join("001-가-카드"), worktrees.join("002-나-카드"));

    std::thread::scope(|sc| {
        let ha = sc.spawn(|| {
            send_write(
                &data,
                &a,
                "Use the Write tool to create the file result-a.txt in the current working directory \
                 with the content 'a'. Use a relative path. Then reply 'done'.",
            )
        });
        let hb = sc.spawn(|| {
            send_write(
                &data,
                &b,
                "Use the Write tool to create the file result-b.txt in the current working directory \
                 with the content 'b'. Use a relative path. Then reply 'done'.",
            )
        });
        ha.join().unwrap();
        hb.join().unwrap();
    });
    assert!(wa.join("result-a.txt").is_file());
    assert!(wb.join("result-b.txt").is_file());
    assert!(!wa.join("result-b.txt").exists());
    assert!(!wb.join("result-a.txt").exists());
    assert!(!repo.join("result-a.txt").exists() && !repo.join("result-b.txt").exists());
    let ledger = json(&data, &["log", "list", "--json"]);
    let rows = ledger.as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for r in rows {
        let e = json(&data, &["log", "show", &r["id"].to_string(), "--json"]);
        let files: Vec<(String, bool, bool)> = e["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| {
                (
                    f["path"].as_str().unwrap().to_string(),
                    f["tool"].as_bool().unwrap(),
                    f["git"].as_bool().unwrap(),
                )
            })
            .collect();
        let want = if e["node_id"] == serde_json::from_str::<Value>(&a).unwrap() {
            "result-a.txt"
        } else {
            "result-b.txt"
        };
        assert_eq!(files, [(want.to_string(), true, true)], "{e}");
        assert_eq!(e["git_checked"], true);
    }
}
