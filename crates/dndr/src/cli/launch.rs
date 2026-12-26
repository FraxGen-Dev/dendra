use dendra_core::t;
use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use dendra_core::adapter::claude::is_parent_session_var;
use dendra_core::proto::{Request, Response};
use dendra_core::{ipc, logfile, paths, proc};

use super::Fail;

pub trait Launcher: Send + Sync {
    fn ensure_running(&self) -> Result<(), Fail>;

    fn notices(&self) -> Vec<String> {
        Vec::new()
    }
}

pub struct Never;

impl Launcher for Never {
    fn ensure_running(&self) -> Result<(), Fail> {
        Err(Fail::NoDaemon(
            t!(
                "데몬이 실행 중이 아닙니다. `--no-start`를 주어 띄우지 않았습니다. \
                 `dndr daemon run`으로 띄우거나 `--no-start` 없이 다시 실행하십시오."
            )
            .into(),
        ))
    }
}

pub struct InTurn;

pub fn in_turn() -> &'static str {
    t!(
        "Dendra가 꺼져 있습니다. 에이전트 밖에서 dndr을 한 번 여십시오(사람의 터미널에서 \
         `dndr`이나 `dndr daemon run`). 이 명령은 에이전트 턴 안에서 불려 데몬을 띄우지 않았습니다. 턴 안에서 띄운 \
         데몬과 브라우저는 턴이 끝날 때 함께 끝납니다."
    )
}

impl Launcher for InTurn {
    fn ensure_running(&self) -> Result<(), Fail> {
        Err(Fail::NoDaemon(in_turn().into()))
    }
}

pub const START_TIMEOUT: Duration = Duration::from_secs(15);

pub const LOG_FILE: &str = "daemon.log";

pub const START_LOCK: &str = "daemon-start.lock";

pub const PING_TIMEOUT: Duration = Duration::from_secs(5);

pub struct Spawn {
    exe: PathBuf,
    data_dir: PathBuf,
    timeout: Duration,
    ping_timeout: Duration,
    notices: Mutex<Vec<String>>,
}

impl Spawn {
    pub fn new(exe: PathBuf, data_dir: PathBuf) -> Self {
        Spawn {
            exe,
            data_dir,
            timeout: START_TIMEOUT,
            ping_timeout: PING_TIMEOUT,
            notices: Mutex::new(Vec::new()),
        }
    }

    pub fn with_ping_timeout(mut self, t: Duration) -> Self {
        self.ping_timeout = t;
        self
    }

    fn fail(&self, why: String) -> Fail {
        Fail::NoDaemon(t!("데몬을 띄우지 못했습니다: {why}", why = why))
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Alive {
    Yes,
    No,
    Hung,
}

fn ping(pipe: &str, timeout: Duration) -> Alive {
    match ipc::request_within(pipe, &Request::Ping, timeout) {
        Ok(Response::Pong { .. }) => Alive::Yes,
        Err(e) if e.kind() == std::io::ErrorKind::TimedOut => Alive::Hung,
        _ => Alive::No,
    }
}

fn hung_text(timeout: Duration, log: &Path) -> String {
    t!(
        "데몬이 연결은 받았지만 {secs}초 안에 응답하지 않습니다(멈췄을 수 있습니다). 새로 띄우지 않았습니다. \
         잠시 뒤 다시 하고, 그래도 같으면 작업 관리자에서 데몬(`dndr daemon run`)을 끈 뒤 다시 하십시오. 데몬 기록: {log}",
        secs = timeout.as_secs_f32(),
        log = log.display()
    )
}

impl Launcher for Spawn {
    fn ensure_running(&self) -> Result<(), Fail> {
        paths::create_data_dir(&self.data_dir).map_err(|e| {
            self.fail(t!(
                "데이터 폴더를 만들 수 없습니다: {dir}: {e}",
                dir = self.data_dir.display(),
                e = e
            ))
        })?;
        let dir = paths::canonical_data_dir(&self.data_dir).map_err(|e| {
            self.fail(t!(
                "데이터 폴더의 최종 경로를 얻을 수 없습니다: {dir}: {e}",
                dir = self.data_dir.display(),
                e = e
            ))
        })?;
        let pipe = paths::pipe_name(&dir);
        let log = dir.join(LOG_FILE);
        let _lock = start_lock(&dir).map_err(|e| self.fail(e))?;
        match ping(&pipe, self.ping_timeout) {
            Alive::Yes => return Ok(()),
            Alive::Hung => return Err(Fail::NoDaemon(hung_text(self.ping_timeout, &log))),
            Alive::No => {}
        }
        let err = open_log(&log).map_err(|e| self.fail(e))?;

        let mut cmd = Command::new(&self.exe);
        cmd.arg("--data-dir")
            .arg(&dir)
            .args(["daemon", "run"])
            .current_dir(&dir);
        for (k, _) in std::env::vars_os() {
            if k.to_str().is_some_and(is_parent_session_var) {
                cmd.env_remove(&k);
            }
        }
        let started = proc::spawn_detached(&mut cmd, Some(&err)).map_err(|e| {
            self.fail(t!(
                "{exe}를 띄울 수 없습니다: {e}",
                exe = self.exe.display(),
                e = e
            ))
        })?;
        drop(err);
        let pid = started.child.id();
        let mut child = started.child;
        let waited = wait_ready(
            &|| ping(&pipe, self.ping_timeout) == Alive::Yes,
            &mut || match child.try_wait() {
                Ok(Some(st)) => Some(st.to_string()),
                Ok(None) => None,
                Err(e) => Some(t!("상태를 알 수 없음: {e}", e = e)),
            },
            self.timeout,
            Duration::from_millis(50),
        );
        match waited {
            Ok(()) => {
                let mut notes = self.notices.lock().unwrap_or_else(|e| e.into_inner());
                notes.push(t!(
                    "데몬을 띄웠습니다(pid {pid}, 데이터 폴더 {dir}). 명령과 화면이 끝나도 데몬은 남습니다. \
                     끄려면 `dndr daemon stop`입니다. 데몬 기록: {log}",
                    pid = pid,
                    dir = dir.display(),
                    log = log.display()
                ));
                if started.in_job && !started.broke_away {
                    notes.push(
                        t!(
                            "데몬을 이 프로세스가 든 Job에서 빼내지 못했습니다(Job이 허락하지 않음). \
                             그 Job이 닫히면(띄운 터미널이나 도구가 끝나면) 데몬도 함께 끝날 수 있습니다."
                        )
                        .into(),
                    );
                }
                Ok(())
            }
            Err(Waited::Exited(status)) => Err(self.fail(t!(
                "데몬이 준비되기 전에 끝났습니다({status}). 데몬 기록 {log}의 끝:\n{tail}",
                status = status,
                log = log.display(),
                tail = log_tail(&log)
            ))),
            Err(Waited::Timeout) => Err(self.fail(timeout_text(pid, self.timeout, &log))),
        }
    }

    fn notices(&self) -> Vec<String> {
        std::mem::take(&mut *self.notices.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

fn timeout_text(pid: u32, timeout: Duration, log: &Path) -> String {
    t!(
        "데몬(pid {pid})이 {secs}초 안에 응답하지 않았습니다. 데몬 기록: {log}. \
         늦게 뜨는 중이면 잠시 뒤 다시 실행하고, 멈춰 있으면 `dndr daemon stop`이나 작업 관리자로 끄십시오.",
        pid = pid,
        secs = timeout.as_secs(),
        log = log.display()
    )
}

fn start_lock(dir: &Path) -> Result<File, String> {
    let path = dir.join(START_LOCK);
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|e| {
            t!(
                "띄우기 잠금 파일을 열 수 없습니다: {path}: {e}",
                path = path.display(),
                e = e
            )
        })?;
    f.lock().map_err(|e| {
        t!(
            "띄우기 잠금을 잡을 수 없습니다: {path}: {e}",
            path = path.display(),
            e = e
        )
    })?;
    Ok(f)
}

fn open_log(path: &Path) -> Result<File, String> {
    if std::fs::metadata(path).is_ok_and(|m| m.len() > logfile::LOG_MAX) {
        let _ = std::fs::rename(path, logfile::old_path(path));
    }
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| {
            t!(
                "데몬 기록 파일을 열 수 없습니다: {path}: {e}",
                path = path.display(),
                e = e
            )
        })?;
    let _ = writeln!(
        f,
        "--- {}",
        t!("dndr(pid {pid})가 데몬을 띄운다", pid = std::process::id())
    );
    Ok(f)
}

fn log_tail(path: &Path) -> String {
    let Ok(text) = std::fs::read(path) else {
        return t!("(읽을 수 없음)").into();
    };
    let text = String::from_utf8_lossy(&text);
    let last = text.rfind("--- dndr(").unwrap_or(0);
    let lines: Vec<&str> = text[last..].lines().skip(1).collect();
    let tail = &lines[lines.len().saturating_sub(10)..];
    if tail.is_empty() {
        t!("(비어 있음)").into()
    } else {
        tail.join("\n")
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Waited {
    Exited(String),
    Timeout,
}

const GRACE: Duration = Duration::from_secs(2);

pub fn wait_ready(
    ready: &dyn Fn() -> bool,
    exited: &mut dyn FnMut() -> Option<String>,
    timeout: Duration,
    poll: Duration,
) -> Result<(), Waited> {
    let start = Instant::now();
    let mut gone: Option<(String, Instant)> = None;
    loop {
        if ready() {
            return Ok(());
        }
        if gone.is_none()
            && let Some(st) = exited()
        {
            gone = Some((st, Instant::now()));
        }
        if let Some((st, at)) = &gone
            && at.elapsed() >= GRACE.min(timeout)
        {
            return Err(Waited::Exited(st.clone()));
        }
        if start.elapsed() >= timeout {
            return Err(match gone {
                Some((st, _)) => Waited::Exited(st),
                None => Waited::Timeout,
            });
        }
        std::thread::sleep(poll);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const POLL: Duration = Duration::from_millis(5);

    #[test]
    fn 응답하면_바로_돌아온다() {
        let n = Cell::new(0);
        let ready = || {
            n.set(n.get() + 1);
            n.get() >= 3
        };
        assert_eq!(
            wait_ready(&ready, &mut || None, Duration::from_secs(5), POLL),
            Ok(())
        );
        assert_eq!(n.get(), 3);
    }

    #[test]
    fn 시간_안에_응답하지_않으면_시간_초과다() {
        let t = Instant::now();
        let r = wait_ready(&|| false, &mut || None, Duration::from_millis(200), POLL);
        assert_eq!(r, Err(Waited::Timeout));
        assert!(t.elapsed() >= Duration::from_millis(200));
        assert!(t.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn 띄운_프로세스가_끝나면_잠깐_더_보고_그_상태로_실패한다() {
        let t = Instant::now();
        let r = wait_ready(
            &|| false,
            &mut || Some("exit code: 1".into()),
            Duration::from_secs(30),
            POLL,
        );
        assert_eq!(r, Err(Waited::Exited("exit code: 1".into())));
        assert!(t.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn 띄운_것이_끝나도_다른_데몬이_곧_응답하면_성공이다() {
        let n = Cell::new(0);
        let ready = || {
            n.set(n.get() + 1);
            n.get() > 10
        };
        let r = wait_ready(
            &ready,
            &mut || Some("exit code: 1".into()),
            Duration::from_secs(30),
            POLL,
        );
        assert_eq!(r, Ok(()));
    }

    #[test]
    fn 시간_초과_문장은_기다린_초와_기록_파일을_알린다() {
        let log = Path::new(r"C:\시험 폴더\데이터 폴더\daemon.log");
        let t = timeout_text(4321, Duration::from_secs(15), log);
        assert!(t.contains("pid 4321"), "{t}");
        assert!(t.contains("15초 안에 응답하지 않았습니다"), "{t}");
        assert!(t.contains(r"C:\시험 폴더\데이터 폴더\daemon.log"), "{t}");
    }

    #[test]
    fn 띄우지_못하면_까닭과_실행_파일을_알린다() {
        let tmp = crate::scratch::Scratch::new("띄우기");
        let root = tmp.to_path_buf();
        let dir = root.join(dendra_core::paths::native(r"하위 폴더\데이터 폴더"));
        let s = Spawn {
            exe: PathBuf::from(r"C:\없는 폴더\dndr.exe"),
            data_dir: dir.clone(),
            timeout: Duration::from_secs(7),
            ping_timeout: PING_TIMEOUT,
            notices: Mutex::new(Vec::new()),
        };
        let e = s.ensure_running().unwrap_err();
        assert_eq!(e.code(), 3);
        assert!(e.message().starts_with("데몬을 띄우지 못했습니다"), "{e:?}");
        assert!(e.message().contains(r"C:\없는 폴더\dndr.exe"), "{e:?}");
    }

    #[test]
    fn 기록의_끝은_마지막_띄우기_뒤의_줄이다() {
        let tmp = crate::scratch::Scratch::new("기록 끝");
        let dir = tmp.to_path_buf();
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join(LOG_FILE);
        std::fs::write(
            &log,
            "--- dndr(pid 1)가 데몬을 띄운다\n옛 줄\n--- dndr(pid 2)가 데몬을 띄운다\n새 줄 하나\n새 줄 둘\n",
        )
        .unwrap();
        assert_eq!(log_tail(&log), "새 줄 하나\n새 줄 둘");
    }

    #[test]
    fn 띄우지_않는_쪽은_종료_코드_3이다() {
        assert_eq!(Never.ensure_running().unwrap_err().code(), 3);
    }

    #[test]
    fn 턴_안에서는_띄우지_않고_에이전트_밖에서_열라고_알린다() {
        let e = InTurn.ensure_running().unwrap_err();
        assert_eq!(e.code(), 3);
        assert!(e.message().starts_with("Dendra가 꺼져 있습니다"), "{e:?}");
        assert!(
            e.message()
                .contains("에이전트 밖에서 dndr을 한 번 여십시오"),
            "{e:?}"
        );
    }

    #[test]
    fn 멈춘_데몬에는_시간_안에_포기하고_새로_띄우지_않는다() {
        let tmp = crate::scratch::Scratch::new("멈춘 데몬");
        let root = tmp.to_path_buf();
        let dir = root.join(dendra_core::paths::native(r"하위 폴더\데이터 폴더"));
        dendra_core::paths::create_data_dir(&dir).unwrap();
        let canon = dendra_core::paths::canonical_data_dir(&dir).unwrap();
        let name = dendra_core::paths::pipe_name(&canon);
        let mut listener = dendra_core::ipc::Listener::bind(&name).unwrap();
        std::thread::spawn(move || {
            let mut held = Vec::new();
            while let Ok(c) = listener.accept() {
                held.push(c);
            }
        });
        let s = Spawn {
            exe: PathBuf::from(r"C:\없는 폴더\dndr.exe"),
            data_dir: dir.clone(),
            timeout: Duration::from_secs(7),
            ping_timeout: Duration::from_millis(300),
            notices: Mutex::new(Vec::new()),
        };
        for _ in 0..2 {
            let t = Instant::now();
            let e = s.ensure_running().unwrap_err();
            assert_eq!(e.code(), 3);
            assert!(e.message().contains("응답하지 않습니다"), "{e:?}");
            assert!(e.message().contains("새로 띄우지 않았습니다"), "{e:?}");
            assert!(e.message().contains("daemon.log"), "{e:?}");
            assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
        }
        assert!(!dir.join(LOG_FILE).exists());
        dendra_core::ipc::remove_socket_file(&dir);
    }
}
