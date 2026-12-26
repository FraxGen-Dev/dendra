#[path = "../../dendra-core/src/scratch.rs"]
mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use dendra_core::ipc;
use dendra_core::paths;
use dendra_core::proto::{Request, Response};

struct Daemon(Child, PathBuf);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        dendra_core::ipc::remove_socket_file(&self.1);
    }
}

fn temp_data_dir(tag: &str) -> (scratch::Scratch, PathBuf) {
    let top = scratch::Scratch::new(tag);
    let dir = top.join("데이터 폴더");
    (top, dir)
}

fn start(dir: &Path) -> Daemon {
    Daemon(
        Command::new(env!("CARGO_BIN_EXE_dndr"))
            .arg("--data-dir")
            .arg(dir)
            .args(["daemon", "run"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("dndr daemon run 실행"),
        dir.to_path_buf(),
    )
}

fn wait_ready(pipe: &str) -> u32 {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match ipc::request(pipe, &Request::Ping) {
            Ok(Response::Pong { pid, .. }) => return pid,
            Ok(other) => panic!("예상하지 못한 응답: {other:?}"),
            Err(e) if Instant::now() < deadline => {
                let _ = e;
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => panic!("데몬이 준비되지 않았습니다: {e}"),
        }
    }
}

#[test]
fn 데몬은_한글_공백_경로에서_뜨고_두번째_데몬을_거부하고_요청으로_끝난다() {
    let (_tmp, dir) = temp_data_dir("데몬");
    let pipe = pipe_for(&dir);

    let mut d = start(&dir);
    let pid = wait_ready(&pipe);
    assert_eq!(pid, d.0.id());

    let second = Command::new(env!("CARGO_BIN_EXE_dndr"))
        .arg("--data-dir")
        .arg(&dir)
        .args(["daemon", "run"])
        .output()
        .unwrap();
    assert!(!second.status.success());
    let err = String::from_utf8_lossy(&second.stderr);
    assert!(err.contains("이미 실행 중"), "stderr: {err}");

    match ipc::request(
        &pipe,
        &Request::NodeAdd(dendra_core::store::NewNode {
            parent_id: Some(999),
            kind: "card".into(),
            title: "없는 부모".into(),
        }),
    ) {
        Ok(Response::Error { message }) => assert!(message.contains("999")),
        other => panic!("예상하지 못한 응답: {other:?}"),
    }
    wait_ready(&pipe);

    match ipc::request(
        &pipe,
        &Request::PickFolder {
            purpose: dendra_core::proto::FolderPurpose::Repo,
            start: None,
        },
    ) {
        Ok(Response::Error { message }) => assert!(message.contains("웹 화면에서만"), "{message}"),
        other => panic!("예상하지 못한 응답: {other:?}"),
    }

    assert_eq!(
        ipc::request(&pipe, &Request::Shutdown).unwrap(),
        Response::Ok
    );
    let status = d.0.wait().unwrap();
    assert!(status.success());
    assert!(paths::db_path(&dir).is_file());
    #[cfg(unix)]
    assert!(!Path::new(&pipe).exists(), "소켓 파일이 남았다: {pipe}");

    let e = ipc::request(&pipe, &Request::Ping).unwrap_err();
    assert!(ipc::is_not_running(&e), "{e:?}");

    drop(d);
}

#[test]
fn 연결했다가_바로_끊는_클라이언트가_많아도_데몬은_살아_있다() {
    let (_tmp, dir) = temp_data_dir("연결 폭주");
    let pipe = pipe_for(&dir);
    let mut d = start(&dir);
    wait_ready(&pipe);

    let workers: Vec<_> = (0..8)
        .map(|_| {
            let pipe = pipe.clone();
            std::thread::spawn(move || {
                for _ in 0..100 {
                    let _ = ipc::connect(&pipe, Duration::from_millis(200));
                }
            })
        })
        .collect();
    for w in workers {
        w.join().unwrap();
    }

    assert!(
        d.0.try_wait().unwrap().is_none(),
        "연결 폭주 뒤 데몬이 끝났다"
    );
    match ipc::request(&pipe, &Request::NodeList) {
        Ok(Response::Nodes { nodes }) => assert!(nodes.is_empty()),
        other => panic!("연결 폭주 뒤 node list 실패: {other:?}"),
    }

    assert_eq!(
        ipc::request(&pipe, &Request::Shutdown).unwrap(),
        Response::Ok
    );
    assert!(d.0.wait().unwrap().success());
    drop(d);
}

fn pipe_for(dir: &Path) -> String {
    std::fs::create_dir_all(dir).unwrap();
    paths::pipe_name(&paths::canonical_data_dir(dir).unwrap())
}
#[test]
fn 짧은_이름으로_같은_폴더를_가리켜도_두번째_데몬은_거부된다() {
    let (_tmp, dir) = temp_data_dir("짧은 이름");
    let pipe = pipe_for(&dir);
    let Some(short) = paths::short_path(&dir) else {
        eprintln!(
            "건너뜀: 이 볼륨은 8.3 짧은 이름을 만들지 않는다 ({})",
            dir.display()
        );
        return;
    };
    assert_ne!(short, dir);

    let mut d = start(&dir);
    let pid = wait_ready(&pipe);

    let second = Command::new(env!("CARGO_BIN_EXE_dndr"))
        .arg("--data-dir")
        .arg(&short)
        .args(["daemon", "run"])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&second.stderr);
    assert!(
        !second.status.success(),
        "짧은 이름 {short:?}로 두 번째 데몬이 떴다"
    );
    assert!(err.contains("이미 실행 중"), "stderr: {err}");

    let short_pipe = paths::pipe_name(&paths::canonical_data_dir(&short).unwrap());
    assert_eq!(short_pipe, pipe);
    assert_eq!(wait_ready(&short_pipe), pid);

    assert_eq!(
        ipc::request(&pipe, &Request::Shutdown).unwrap(),
        Response::Ok
    );
    assert!(d.0.wait().unwrap().success());
    drop(d);
}

#[test]
fn 잠금_파일이_잡혀_있으면_데몬은_뜨지_않는다() {
    let (_tmp, dir) = temp_data_dir("잠금");
    std::fs::create_dir_all(&dir).unwrap();
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(paths::lock_path(&dir))
        .unwrap();
    lock.try_lock().unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_dndr"))
        .arg("--data-dir")
        .arg(&dir)
        .args(["daemon", "run"])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "잠금이 잡혀 있는데 데몬이 떴다");
    assert!(
        err.contains("이미 실행 중") && err.contains("dendrad.lock"),
        "stderr: {err}"
    );
    assert!(
        !paths::db_path(&dir).exists(),
        "잠금에 막혔는데 DB를 열었다"
    );

    drop(lock);
}

#[cfg(unix)]
#[test]
fn 그룹이_쓸_수_있는_데이터_폴더에서도_데몬이_뜨고_소켓은_임시_폴더에_둔다() {
    use std::os::unix::fs::PermissionsExt;
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = Path::new("/tmp").join(format!("dendra 시험 0775 {n}"));
    std::fs::create_dir(&dir).unwrap();
    let _g = scratch::Scratch(dir.clone());
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o775)).unwrap();
    let pipe = pipe_for(&dir);
    assert!(!Path::new(&pipe).starts_with(&dir), "{pipe}");

    let mut c = Command::new(env!("CARGO_BIN_EXE_dndr"));
    c.arg("--data-dir")
        .arg(&dir)
        .args(["daemon", "run"])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let other_tmp = Path::new("/tmp").join(format!("dendra 시험 다른 TMPDIR {n}"));
    let _g2 = scratch::Scratch(other_tmp.clone());
    if cfg!(target_os = "linux") {
        std::fs::create_dir(&other_tmp).unwrap();
        c.env("TMPDIR", &other_tmp);
    }
    let mut d = Daemon(c.spawn().expect("dndr daemon run 실행"), dir.clone());
    assert_eq!(wait_ready(&pipe), d.0.id());

    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let second = Command::new(env!("CARGO_BIN_EXE_dndr"))
        .arg("--data-dir")
        .arg(&dir)
        .args(["daemon", "run"])
        .output()
        .unwrap();
    assert!(!second.status.success());
    let err = String::from_utf8_lossy(&second.stderr);
    assert!(
        err.contains("이미 실행 중") && err.contains("닿지 않습니다"),
        "stderr: {err}"
    );
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o775)).unwrap();
    assert_eq!(wait_ready(&pipe), d.0.id());

    let sock_dir = Path::new(&pipe).parent().unwrap();
    let mode = std::fs::metadata(sock_dir).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700, "{}", sock_dir.display());
    assert!(paths::db_path(&dir).is_file());
    let mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o775);

    assert_eq!(
        ipc::request(&pipe, &Request::Shutdown).unwrap(),
        Response::Ok
    );
    assert!(d.0.wait().unwrap().success());
    assert!(!Path::new(&pipe).exists(), "소켓 파일이 남았다: {pipe}");
    drop(d);
}

#[test]
fn 폴더_고르기_하위_명령은_인자가_맞지_않으면_창을_띄우지_않는다() {
    let (_top, dir) = temp_data_dir("폴더 고르기 하위 명령");
    for extra in [&[][..], &["하나"][..], &["a", "b", "c", "d"][..]] {
        let out = Command::new(env!("CARGO_BIN_EXE_dndr"))
            .arg(dendra_daemon::PICK_FOLDER_ARG)
            .args(extra)
            .env("DENDRA_HOME", &dir)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{extra:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        let v: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(v["r"], "bad_args", "{text}");
        assert!(!dir.exists(), "데이터 폴더를 만들었다");
    }
    let help = Command::new(env!("CARGO_BIN_EXE_dndr"))
        .arg("--help")
        .env("DENDRA_HOME", &dir)
        .output()
        .unwrap();
    let help = String::from_utf8_lossy(&help.stdout);
    assert!(!help.contains(dendra_daemon::PICK_FOLDER_ARG), "{help}");

    let mut child = Command::new(env!("CARGO_BIN_EXE_dndr"))
        .arg(dendra_daemon::PICK_FOLDER_ARG)
        .args([
            "Dendra: 폴더 고르기",
            "회사 지식 저장소를 고르십시오",
            r"C:\가 나",
        ])
        .env("DENDRA_HOME", &dir)
        .env("DENDRA_JOB", std::process::id().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while child.try_wait().unwrap().is_none() {
        if std::time::Instant::now() > until {
            let _ = child.kill();
            panic!("창을 띄우고 기다렸다");
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    let v: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
    let want = if cfg!(windows) {
        "not_daemon"
    } else {
        "unsupported"
    };
    assert_eq!(v["r"], want, "{text}");
    assert!(!dir.exists(), "데이터 폴더를 만들었다");
}
