use dendra_core::t;
use std::time::Duration;

use dendra_core::proto::{Request, Response};
use dendra_core::{ipc, logfile};

use super::args;
use super::fail::unexpected;
use super::registry::{Bare, Command, Group, Section};
use super::{Ctx, Fail};

pub static GROUP: Group = Group {
    name: "daemon",
    section: Section::Start,
    about: || t!("데몬을 띄우거나 끈다"),
    commands: &[
        Command {
            verb: "run",
            usage: || t!("daemon run"),
            about: || {
                t!(
                    "데몬을 앞에서 돌린다(Ctrl+C나 `dndr daemon stop`으로 끝난다). 데몬이 필요한 명령과 인자 없는\n\
                    dndr은 데몬이 없으면 이것을 뒤에서 띄운다. 데몬은 사람이 건 예약, 넘기기 규칙, 남의 트리거로만\n\
                    스스로 모델을 부른다(dndr schedule). 구독 로그인이면 예약과 넘기기는 준비만 하고\n\
                    사람이 `dndr schedule start`나 웹 화면에서 시작한다.\n\
                    한 데이터 폴더에 데몬은 하나다. 이미 있으면 거절한다."
                )
            },
            model: false,
        },
        Command {
            verb: "stop",
            usage: || t!("daemon stop"),
            about: || {
                t!(
                    "데몬을 끄고, 데몬 프로세스가 실제로 끝날 때까지 기다린다. 진행 중인 턴은 중단된다.\n\
                    데몬을 띄우지 않는다. 데몬이 없으면 종료 코드 3이다."
                )
            },
            model: false,
        },
    ],
    bare: Bare::Help,
    autostart: super::registry::Autostart::No,
    run,
};

const STOP_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, PartialEq, Eq)]
enum Verb {
    Run,
    Stop,
}

fn parse(a: &[String]) -> Result<Verb, Fail> {
    let p = args::parse("daemon", a, &[])?;
    match p.positional.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["run"] => Ok(Verb::Run),
        ["stop"] => Ok(Verb::Stop),
        _ => Err(Fail::usage(t!(
            "알 수 없는 daemon 명령: {args}",
            args = p.positional.join(" ")
        ))),
    }
}

fn run(a: &[String], ctx: &mut Ctx) -> Result<(), Fail> {
    match parse(a)? {
        Verb::Run => {
            let onboard = match crate::onboard::web::WebOnboard::new() {
                Ok(o) => {
                    let o = o.with_data(ctx.place.dir().to_path_buf());
                    Some(std::sync::Arc::new(o) as std::sync::Arc<dyn dendra_daemon::Onboarding>)
                }
                Err(e) => {
                    eprintln!("dndr daemon: {}", t!("웹 온보딩을 쓸 수 없다: {e}", e = e));
                    None
                }
            };
            keep_log_small(ctx.place.dir().join(super::launch::LOG_FILE));
            dendra_daemon::run_with(Some(ctx.place.dir().to_path_buf()), onboard)
                .map_err(Fail::Other)
        }
        Verb::Stop => stop(ctx),
    }
}

fn keep_log_small(path: std::path::PathBuf) {
    let test_max = std::env::var("DENDRA_TEST_LOG_MAX")
        .ok()
        .and_then(|v| v.parse::<u64>().ok());
    let (max, every) = match test_max {
        Some(m) => (m, Duration::from_millis(100)),
        None => (logfile::LOG_MAX, Duration::from_secs(60)),
    };
    let _ = std::thread::Builder::new()
        .name("dendra-daemon-log".into())
        .spawn(move || {
            loop {
                std::thread::sleep(every);
                if let Err(e) = logfile::rotate_stderr(&path, max) {
                    eprintln!(
                        "dndr daemon: {}",
                        t!(
                            "기록 파일을 돌리지 못했다: {path}: {e}",
                            path = path.display(),
                            e = e
                        )
                    );
                    std::thread::sleep(Duration::from_secs(600));
                }
            }
        });
}

fn stop(ctx: &mut Ctx) -> Result<(), Fail> {
    let pid = match ctx.daemon.request(&Request::Ping)? {
        Response::Pong { pid, .. } => pid,
        other => return Err(unexpected(other)),
    };
    let process = ipc::Process::open(pid).map_err(|e| {
        Fail::Other(t!(
            "데몬 프로세스(pid {pid})를 열 수 없습니다: {e}",
            pid = pid,
            e = e
        ))
    })?;
    match ctx.daemon.request(&Request::Shutdown)? {
        Response::Ok => {}
        other => return Err(unexpected(other)),
    }
    match process.wait(STOP_TIMEOUT) {
        Ok(true) => {
            ctx.out.line(t!("데몬을 껐습니다."));
            Ok(())
        }
        Ok(false) => Err(Fail::Other(t!(
            "데몬(pid {pid})이 {secs}초 안에 끝나지 않았습니다.",
            pid = pid,
            secs = STOP_TIMEOUT.as_secs()
        ))),
        Err(e) => Err(Fail::Other(t!(
            "데몬(pid {pid})이 끝나기를 기다리지 못했습니다: {e}",
            pid = pid,
            e = e
        ))),
    }
}
