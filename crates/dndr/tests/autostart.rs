#[path = "../../dendra-core/src/scratch.rs"]
mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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

struct Stopper(PathBuf);

impl Drop for Stopper {
    fn drop(&mut self) {
        let _ = dndr(&self.0, &["--no-start", "daemon", "stop"]);
    }
}

fn dndr(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dndr"))
        .arg("--data-dir")
        .arg(dir)
        .args(args)
        .output()
        .expect("dndr 실행")
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn started_pid(err: &str) -> Option<u32> {
    let i = err.find("데몬을 띄웠습니다(pid ")? + "데몬을 띄웠습니다(pid ".len();
    err[i..].split(',').next()?.trim().parse().ok()
}

fn status_pid(dir: &Path) -> Option<u32> {
    let o = dndr(dir, &["status", "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).ok()?;
    v["daemon"]["pid"].as_u64().map(|p| p as u32)
}

#[test]
fn 명령이_데몬을_띄우고_명령이_끝나도_데몬은_남는다() {
    let root = temp_root("띄우기");
    let data = root
        .0
        .join(dendra_core::paths::native(r"데이터 폴더\회사 가"));
    let _stop = Stopper(data.clone());

    let o = dndr(&data, &["status"]);
    assert_eq!(o.status.code(), Some(3), "{}", stderr(&o));
    assert!(String::from_utf8_lossy(&o.stdout).contains("실행 중이 아님"));
    assert_eq!(dndr(&data, &["daemon", "stop"]).status.code(), Some(3));
    assert_eq!(
        dndr(&data, &["--no-start", "node", "list"]).status.code(),
        Some(3)
    );
    assert!(!data.exists(), "띄우지 않는 명령이 폴더를 만들었다");

    let t = Instant::now();
    let o = dndr(
        &data,
        &["node", "add", "--kind", "company", "--title", "한글 회사"],
    );
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(t.elapsed() < Duration::from_secs(30));
    assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), "1");
    let err = stderr(&o);
    let pid = started_pid(&err).unwrap_or_else(|| panic!("띄운 pid가 없다: {err}"));
    assert!(err.contains("dndr daemon stop"), "{err}");
    assert!(err.contains("daemon.log"), "{err}");

    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(status_pid(&data), Some(pid));
    let o = dndr(&data, &["node", "list"]);
    assert!(o.status.success());
    assert!(String::from_utf8_lossy(&o.stdout).contains("1 company 한글 회사"));
    assert!(started_pid(&stderr(&o)).is_none(), "다시 띄우면 안 된다");

    let log = std::fs::read_to_string(data.join("daemon.log")).unwrap();
    assert!(log.contains("가 데몬을 띄운다"), "{log}");
    assert!(log.contains("dndr daemon: 시작"), "{log}");

    let o = dndr(&data, &["daemon", "stop"]);
    assert!(o.status.success(), "{}", stderr(&o));
    assert_eq!(dndr(&data, &["status"]).status.code(), Some(3));
}

#[test]
fn 두_명령이_함께_띄워도_데몬은_하나다() {
    let root = temp_root("띄우기 겨루기");
    let data = root
        .0
        .join(dendra_core::paths::native(r"데이터 폴더\동시에 띄우기"));
    let _stop = Stopper(data.clone());
    let handles: Vec<_> = (0..4)
        .map(|i| {
            let data = data.clone();
            std::thread::spawn(move || {
                let title = format!("동시 {i}");
                dndr(&data, &["node", "add", "--kind", "card", "--title", &title])
            })
        })
        .collect();
    let outs: Vec<Output> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    for o in &outs {
        assert!(o.status.success(), "{}", stderr(o));
    }
    let started: Vec<u32> = outs
        .iter()
        .filter_map(|o| started_pid(&stderr(o)))
        .collect();
    assert_eq!(started.len(), 1, "띄운 명령이 하나여야 한다: {started:?}");
    assert_eq!(status_pid(&data), Some(started[0]));
    let log = std::fs::read_to_string(data.join("daemon.log")).unwrap();
    assert_eq!(log.matches("가 데몬을 띄운다").count(), 1, "{log}");
    assert!(!log.contains("이미 실행 중"), "{log}");
    let nodes = dndr(&data, &["node", "list", "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&nodes.stdout).unwrap();
    assert_eq!(v.as_array().unwrap().len(), 4);
}

#[test]
fn 띄우지_못하면_종료_코드_3과_데몬_기록의_끝을_보인다() {
    let root = temp_root("띄우기 실패");
    let data = root
        .0
        .join(dendra_core::paths::native(r"데이터 폴더\못 여는 DB"));
    std::fs::create_dir_all(data.join("dendra.db")).unwrap();
    let _stop = Stopper(data.clone());
    let t = Instant::now();
    let o = dndr(&data, &["node", "list"]);
    assert_eq!(o.status.code(), Some(3), "{}", stderr(&o));
    let err = stderr(&o);
    assert!(err.contains("데몬을 띄우지 못했습니다"), "{err}");
    assert!(err.contains("준비되기 전에 끝났습니다"), "{err}");
    assert!(err.contains("daemon.log"), "{err}");
    assert!(err.contains("dndr: "), "{err}");
    assert!(t.elapsed() < Duration::from_secs(14), "{:?}", t.elapsed());
    assert_eq!(dndr(&data, &["status"]).status.code(), Some(3));
}

#[test]
fn 턴_안에서는_데몬을_띄우지_않고_에이전트_밖에서_열라고_알린다() {
    let root = temp_root("턴 안 띄우기");
    let data = root
        .0
        .join(dendra_core::paths::native(r"데이터 폴더\턴 안"));
    let _stop = Stopper(data.clone());
    let in_turn = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_dndr"))
            .arg("--data-dir")
            .arg(&data)
            .args(args)
            .env("DENDRA_JOB", "4242")
            .env("DENDRA_BROWSER", "none")
            .output()
            .expect("dndr 실행")
    };
    for args in [&["node", "list"][..], &[][..]] {
        let o = in_turn(args);
        assert_eq!(o.status.code(), Some(3), "{args:?}: {}", stderr(&o));
        let err = stderr(&o);
        assert!(err.contains("Dendra가 꺼져 있습니다"), "{err}");
        assert!(
            err.contains("에이전트 밖에서 dndr을 한 번 여십시오"),
            "{err}"
        );
        assert!(started_pid(&err).is_none(), "{err}");
    }
    assert!(!data.join("daemon.log").exists(), "띄우려 했다");
    assert_eq!(dndr(&data, &["status"]).status.code(), Some(3));

    let o = dndr(
        &data,
        &["node", "add", "--kind", "company", "--title", "회사"],
    );
    assert!(o.status.success(), "{}", stderr(&o));
    let o = in_turn(&["node", "list"]);
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(String::from_utf8_lossy(&o.stdout).contains("회사"));
}

#[test]
fn 데몬_기록은_도는_중에도_크면_돌린다() {
    let root = temp_root("기록 돌리기");
    let data = root
        .0
        .join(dendra_core::paths::native(r"데이터 폴더\기록 돌리기"));
    std::fs::create_dir_all(&data).unwrap();
    let _stop = Stopper(data.clone());
    let log = data.join("daemon.log");
    std::fs::write(&log, "옛 기록 OLD-MARKER\n".repeat(150)).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_dndr"))
        .arg("--data-dir")
        .arg(&data)
        .args(["node", "list"])
        .env("DENDRA_TEST_LOG_MAX", "2000")
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", stderr(&o));
    let pid = started_pid(&stderr(&o)).expect("띄웠어야 한다");
    let old = data.join("daemon.log.old");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !old.exists() {
        assert!(Instant::now() < deadline, "돌리지 않았다");
        std::thread::sleep(Duration::from_millis(50));
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    let now = loop {
        let t = std::fs::read_to_string(&log).unwrap_or_default();
        if t.contains("바이트를 넘어 앞의 기록을") {
            break t;
        }
        assert!(Instant::now() < deadline, "새 기록 파일에 쓰지 않았다: {t}");
        std::thread::sleep(Duration::from_millis(50));
    };
    let old_text = std::fs::read_to_string(&old).unwrap();
    assert!(old_text.contains("OLD-MARKER"), "{old_text}");
    assert_eq!(
        format!("{old_text}{now}")
            .matches("dndr daemon: 시작")
            .count(),
        1,
        "{old_text}\n----\n{now}"
    );
    assert!(!now.contains("OLD-MARKER"), "{now}");
    assert!(now.contains(&format!("pid {pid}")), "{now}");
    assert_eq!(status_pid(&data), Some(pid));
}

#[test]
fn 화면의_데몬_길은_데몬이_죽으면_다시_띄우고_이어_간다() {
    use std::sync::Arc;

    use dendra_core::proto::{Request, Response};
    use dndr::cli::client::{Daemon, Pipe, Place, Revive, SharedApi};
    use dndr::cli::launch::{Launcher, Spawn};
    use dndr::ui::action::Api;

    let root = temp_root("화면 다시 띄우기");
    let data = root
        .0
        .join(dendra_core::paths::native(r"데이터 폴더\화면 길"));
    let _stop = Stopper(data.clone());
    let place = Place::resolve(Some(data.clone())).unwrap();
    let launcher: Arc<dyn Launcher> = Arc::new(Spawn::new(
        PathBuf::from(env!("CARGO_BIN_EXE_dndr")),
        place.dir().to_path_buf(),
    ));
    let daemon: Arc<dyn Daemon> = Arc::new(Revive::new(
        Arc::new(Pipe::new(place.clone())),
        launcher.clone(),
    ));
    let api = SharedApi(daemon.clone());
    let pid = |api: &SharedApi| match api.call(&Request::Ping).unwrap() {
        Response::Pong { pid, .. } => pid,
        r => panic!("{r:?}"),
    };
    let first = pid(&api);
    let o = dndr(&data, &["--no-start", "daemon", "stop"]);
    assert!(o.status.success(), "{}", stderr(&o));
    assert_eq!(status_pid(&data), None);
    let second = pid(&api);
    assert_ne!(first, second);
    assert_eq!(status_pid(&data), Some(second));
    assert!(
        launcher
            .notices()
            .iter()
            .any(|n| n.contains(&format!("pid {second}")))
    );
}

#[cfg(windows)]
#[test]
fn 관리_공유_unc로_준_데이터_폴더도_같은_데몬을_본다() {
    let root = temp_root("UNC 별칭");
    let data = root
        .0
        .join(dendra_core::paths::native(r"데이터 폴더\공유 별칭"));
    let _stop = Stopper(data.clone());
    let s = data.to_str().unwrap();
    let Some(rest) = s.get(3..).filter(|_| s.get(1..3) == Some(r":\")) else {
        return;
    };
    let unc = PathBuf::from(format!(r"\\localhost\{}$\{rest}", &s[..1]));
    let o = dndr(
        &data,
        &["node", "add", "--kind", "company", "--title", "별칭 회사"],
    );
    assert!(o.status.success(), "{}", stderr(&o));
    let pid = status_pid(&data).unwrap();
    let o = dndr(&unc, &["node", "list"]);
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(String::from_utf8_lossy(&o.stdout).contains("별칭 회사"));
    assert!(started_pid(&stderr(&o)).is_none(), "{}", stderr(&o));
    assert!(!stderr(&o).contains("네트워크 경로"), "{}", stderr(&o));
    assert_eq!(status_pid(&unc), Some(pid));
    let o = dndr(
        Path::new(r"\\localhost\없는 공유 폴더\데이터"),
        &["--no-start", "status"],
    );
    assert!(stderr(&o).contains("네트워크 경로(UNC)"), "{}", stderr(&o));
}
