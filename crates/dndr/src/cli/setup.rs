#[cfg(windows)]
use std::time::Duration;

use dendra_core::t;

#[cfg(windows)]
use dendra_core::proto::{Request, Response};

use super::args::{self, flag};
use super::registry::{Autostart, Bare, Command, Group, Section};
use super::{Ctx, Fail};

pub static GROUP: Group = Group {
    name: "setup",
    section: Section::Advanced,
    about: || t!("이 PC에 Dendra 설치와 제거(Windows, 사용자 단위)"),
    commands: &[
        Command {
            verb: "install",
            usage: || t!("setup install"),
            about: || {
                t!(
                    "같은 폴더의 dndr.exe와 창 없는 실행기 dendra.exe를 %LOCALAPPDATA%\\Programs\\Dendra에 놓고,\n\
                    시작 메뉴와 바탕 화면의 바로가기, \"앱 및 기능\"의 제거 항목을 만든다. 관리자 권한을 쓰지 않고\n\
                    PATH를 고치지 않는다. 다시 하면 판을 바꿔 넣는다(도는 데몬은 먼저 끈다). install.ps1이 부른다."
                )
            },
            model: false,
        },
        Command {
            verb: "uninstall",
            usage: || t!("setup uninstall [--quiet [--remove-data]]"),
            about: || {
                t!(
                    "바로가기, 제거 항목, 실행 파일을 지운다. 데몬을 먼저 끈다. 데이터 폴더는 메시지 상자로 묻는다\n\
                    (기본은 남김). 지식 저장소는 지우지 않는다. --quiet는 묻지 않고 데이터 폴더를 남긴다.\n\
                    --remove-data를 함께 주면 데이터 폴더에서 Dendra가 만든 것만 지운다(다른 파일과 git 저장소는\n\
                    남긴다). 설치 폴더의 다른 dndr가 돌고 있으면 아무것도 지우지 않는다."
                )
            },
            model: false,
        },
    ],
    bare: Bare::Help,
    autostart: Autostart::No,
    run,
};

#[derive(Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
enum Verb {
    Install,
    Uninstall { quiet: bool, remove_data: bool },
}

fn parse(a: &[String]) -> Result<Verb, Fail> {
    let p = args::parse("setup", a, &[flag("--quiet"), flag("--remove-data")])?;
    let quiet = p.flag("--quiet");
    let remove_data = p.flag("--remove-data");
    match p.positional.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["install"] if !quiet && !remove_data => Ok(Verb::Install),
        ["uninstall"] if remove_data && !quiet => Err(Fail::usage(t!(
            "--remove-data는 --quiet와 함께만 씁니다(묻는 제거는 메시지 상자로 고릅니다)"
        ))),
        ["uninstall"] => Ok(Verb::Uninstall { quiet, remove_data }),
        _ => Err(Fail::usage(t!(
            "사용법: dndr setup install | setup uninstall [--quiet [--remove-data]]"
        ))),
    }
}

#[cfg(windows)]
const STOP_TIMEOUT: Duration = Duration::from_secs(10);

#[cfg(windows)]
fn stop_daemon(ctx: &Ctx) -> Result<(), String> {
    let pid = match ctx.daemon.request(&Request::Ping) {
        Ok(Response::Pong { pid, .. }) => pid,
        Ok(_) | Err(Fail::NoDaemon(_)) => return Ok(()),
        Err(f) => return Err(f.message().to_string()),
    };
    let process = dendra_core::ipc::Process::open(pid).map_err(|e| {
        t!(
            "데몬 프로세스(pid {pid})를 열 수 없습니다: {e}",
            pid = pid,
            e = e
        )
    })?;
    match ctx.daemon.request(&Request::Shutdown) {
        Ok(Response::Ok) => {}
        Ok(other) => {
            return Err(t!(
                "데몬이 끄기를 받지 않았습니다: {other}",
                other = format!("{other:?}")
            ));
        }
        Err(f) => return Err(f.message().to_string()),
    }
    match process.wait(STOP_TIMEOUT) {
        Ok(true) => Ok(()),
        Ok(false) => Err(t!(
            "데몬(pid {pid})이 {secs}초 안에 끝나지 않았습니다. 작업 관리자에서 dndr.exe를 끝낸 뒤 다시 하십시오.",
            pid = pid,
            secs = STOP_TIMEOUT.as_secs()
        )),
        Err(e) => Err(t!(
            "데몬(pid {pid})을 기다리지 못했습니다: {e}",
            pid = pid,
            e = e
        )),
    }
}

#[cfg(windows)]
fn run(a: &[String], ctx: &mut Ctx) -> Result<(), Fail> {
    use crate::setup::{self, Layout, shown};

    let verb = parse(a)?;
    let layout = Layout::system().map_err(Fail::Other)?;
    match verb {
        Verb::Install => {
            let me = std::env::current_exe()
                .map_err(|e| Fail::Other(t!("이 실행 파일의 경로를 알 수 없습니다: {e}", e = e)))?;
            let src = me
                .parent()
                .ok_or_else(|| Fail::Other(t!("이 실행 파일의 폴더를 알 수 없습니다").into()))?;
            let done = setup::install(src, &layout, &|| stop_daemon(ctx)).map_err(Fail::Other)?;
            ctx.out
                .line(&t!("Dendra를 설치했습니다: {dir}", dir = shown(&done.dir)));
            for l in &done.links {
                ctx.out.line(&t!("바로가기: {path}", path = shown(l)));
            }
            ctx.out.line(t!(
                "바탕 화면이나 시작 메뉴의 Dendra를 누르면 웹 화면이 열립니다. 제거는 설정 > 앱에서 Dendra를 고릅니다."
            ));
            Ok(())
        }
        Verb::Uninstall { quiet, remove_data } => {
            let data_dir = ctx.place.dir().to_path_buf();
            let quiet_ask = Quiet { remove_data };
            let boxes = setup::win::Boxes { layout: &layout };
            let ask: &dyn setup::Ask = if quiet { &quiet_ask } else { &boxes };
            let hooks = setup::Hooks {
                stop_daemon: &|| stop_daemon(ctx),
                others_running: &setup::win::others_running,
                default_data_dir: std::env::var_os("LOCALAPPDATA")
                    .filter(|v| !v.is_empty())
                    .map(|v| std::path::PathBuf::from(v).join("Dendra")),
            };
            let report = setup::uninstall(&layout, &data_dir, ask, &hooks).map_err(Fail::Other)?;
            match report {
                Some(r) if quiet => ctx.out.line(&r.text()),
                Some(_) => {}
                None => ctx.out.line(t!("제거를 그만뒀습니다.")),
            }
            Ok(())
        }
    }
}

#[cfg(not(windows))]
fn run(a: &[String], _ctx: &mut Ctx) -> Result<(), Fail> {
    parse(a)?;
    Err(Fail::Other(
        t!("setup은 Windows용입니다. Linux와 macOS는 install.sh가 dndr를 ~/.local/bin에 놓고, 지울 때는 그 파일을 지웁니다(데이터 폴더 ~/.local/share/dendra는 따로).")
            .into(),
    ))
}

#[cfg(windows)]
struct Quiet {
    remove_data: bool,
}

#[cfg(windows)]
impl crate::setup::Ask for Quiet {
    fn proceed(&self) -> bool {
        true
    }
    fn remove_data(&self, _q: &crate::setup::DataQuestion) -> bool {
        self.remove_data
    }
    fn done(&self, _report: &crate::setup::Report) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn 인자를_읽는다() {
        assert_eq!(parse(&s(&["install"])).unwrap(), Verb::Install);
        assert_eq!(
            parse(&s(&["uninstall"])).unwrap(),
            Verb::Uninstall {
                quiet: false,
                remove_data: false
            }
        );
        assert_eq!(
            parse(&s(&["uninstall", "--quiet", "--remove-data"])).unwrap(),
            Verb::Uninstall {
                quiet: true,
                remove_data: true
            }
        );
        for bad in [
            &["uninstall", "--remove-data"][..],
            &["install", "--quiet"],
            &["install", "x"],
            &["remove"],
            &[],
        ] {
            assert!(matches!(parse(&s(bad)), Err(Fail::Usage { .. })), "{bad:?}");
        }
    }

    #[test]
    fn 지우는_이름은_dendra가_쓰는_이름이다() {
        use crate::setup::data::{DIRS, FILES, WORKTREES};
        let dir = std::path::Path::new("d");
        let name = |p: std::path::PathBuf| p.file_name().unwrap().to_string_lossy().into_owned();
        for f in [
            name(dendra_core::paths::db_path(dir)),
            name(dendra_core::paths::lock_path(dir)),
            dendra_core::paths::SOCKET_FILE.to_string(),
            super::super::launch::LOG_FILE.to_string(),
            format!("{}.old", super::super::launch::LOG_FILE),
            super::super::launch::START_LOCK.to_string(),
        ] {
            assert!(FILES.contains(&f.as_str()), "{f}");
        }
        assert!(DIRS.contains(&super::super::browser::PROFILE_DIR));
        let personal = name(dendra_core::personal::store::Place::in_data(dir).dir);
        assert!(DIRS.contains(&personal.as_str()), "{personal}");
        assert_eq!(WORKTREES, "worktrees");
    }
}
