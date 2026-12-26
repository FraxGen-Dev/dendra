#[path = "../../dendra-core/src/scratch.rs"]
mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

struct Daemon(Child, PathBuf);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        dendra_core::ipc::remove_socket_file(&self.1);
    }
}

fn dndr(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dndr"))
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

fn start(dir: &Path) -> Daemon {
    let d = Daemon(
        Command::new(env!("CARGO_BIN_EXE_dndr"))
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

#[test]
fn 데몬을_끄고_켜도_노드_목록이_남아_있다() {
    let tmp = scratch::Scratch::new("재시작");
    let root = tmp.to_path_buf();
    let dir = root.join(dendra_core::paths::native(r"회사 데이터\노드 저장소"));

    assert_eq!(dndr(&dir, &["node", "list"]).status.code(), Some(3));

    let mut d = start(&dir);
    assert_eq!(
        ok(
            &dir,
            &["node", "add", "--kind", "company", "--title", "회사 A"]
        )
        .trim(),
        "1"
    );
    assert_eq!(
        ok(
            &dir,
            &[
                "node",
                "add",
                "--kind",
                "service",
                "--title",
                "결제 서비스",
                "--parent",
                "1"
            ]
        )
        .trim(),
        "2"
    );
    assert_eq!(
        ok(
            &dir,
            &[
                "node",
                "add",
                "--kind",
                "card",
                "--title",
                r#"카드 "따옴표" 와 C:\경로 공백"#,
                "--parent",
                "2"
            ]
        )
        .trim(),
        "3"
    );
    assert!(
        !dndr(&dir, &["node", "add", "--kind", "team", "--title", "x"])
            .status
            .success()
    );

    let before = ok(&dir, &["node", "list", "--json"]);
    assert!(
        before.contains("회사 A") && before.contains("결제 서비스"),
        "{before}"
    );
    let tree = ok(&dir, &["node", "list"]);
    assert_eq!(
        tree.lines().collect::<Vec<_>>(),
        vec![
            "1 company 회사 A",
            "  2 service 결제 서비스",
            r#"    3 card 카드 "따옴표" 와 C:\경로 공백"#
        ]
    );

    assert!(ok(&dir, &["daemon", "stop"]).contains("껐습니다"));
    let status = d.0.try_wait().unwrap();
    assert!(
        status.is_some_and(|s| s.success()),
        "daemon stop이 돌아왔는데 데몬 프로세스가 아직 살아 있다: {status:?}"
    );
    assert_eq!(dndr(&dir, &["status"]).status.code(), Some(3));
    drop(d);

    let mut d = start(&dir);
    assert_eq!(
        ok(&dir, &["node", "list", "--json"]),
        before,
        "정상 종료 뒤 목록이 달라졌다"
    );

    assert_eq!(
        ok(
            &dir,
            &[
                "node",
                "add",
                "--kind",
                "request",
                "--title",
                "강제 종료 직전 요청",
                "--parent",
                "3"
            ]
        )
        .trim(),
        "4"
    );
    let before_kill = ok(&dir, &["node", "list", "--json"]);
    d.0.kill().unwrap();
    d.0.wait().unwrap();
    drop(d);

    let mut d = start(&dir);
    assert_eq!(
        ok(&dir, &["node", "list", "--json"]),
        before_kill,
        "강제 종료 뒤 목록이 달라졌다"
    );
    ok(&dir, &["daemon", "stop"]);
    assert!(d.0.wait().unwrap().success());
    drop(d);
}

#[test]
fn 데몬을_끄자마자_다시_켜도_이미_실행_중이라고_하지_않는다() {
    let tmp = scratch::Scratch::new("즉시 재시작");
    let root = tmp.to_path_buf();
    let dir = root.join(dendra_core::paths::native(r"회사 데이터\노드 저장소"));

    let mut d = start(&dir);
    ok(
        &dir,
        &["node", "add", "--kind", "company", "--title", "회사 B"],
    );
    for round in 0..5 {
        assert!(ok(&dir, &["daemon", "stop"]).contains("껐습니다"));
        assert!(
            d.0.try_wait().unwrap().is_some(),
            "{round}회차: stop 뒤 데몬이 아직 살아 있다"
        );
        drop(d);
        d = start(&dir);
        assert!(
            d.0.try_wait().unwrap().is_none(),
            "{round}회차: 바로 다시 띄운 데몬이 끝났다(이미 실행 중?)"
        );
        assert!(ok(&dir, &["node", "list"]).contains("회사 B"));
    }
    ok(&dir, &["daemon", "stop"]);
    drop(d);
}
