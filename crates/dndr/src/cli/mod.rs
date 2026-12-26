pub mod args;
pub mod browser;
pub mod client;
pub mod fail;
pub mod launch;
pub mod output;
pub mod registry;
pub mod render;

mod agent;
mod ask;
mod board;
mod card;
mod connect;
mod curator;
mod daemon;
mod find;
mod hosting;
mod hr;
mod init;
mod lang;
mod log;
mod mcp;
mod mcp_files;
mod mcp_work;
mod node;
mod personal;
mod report;
mod role;
mod schedule;
mod session;
mod setup;
mod shot;
mod status;
mod svc;
mod table;

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use dendra_core::adapter::TurnOptions;
use dendra_core::proc;
use dendra_core::proto::{Request, Response};
use dendra_core::t;

pub use fail::Fail;

use browser::{Browser, Opened};
use client::{AutoStart, Daemon, Pipe, Place};
use launch::{InTurn, Launcher, Never, Spawn};
use output::Output;
use registry::{Autostart, Bare};

pub trait Screen {
    fn interactive(&self) -> bool;
    fn open(&self, start: crate::ui::Start) -> Result<(), Fail>;
}

pub struct Ctx<'a> {
    pub out: &'a mut dyn Output,
    pub daemon: &'a dyn Daemon,
    pub screen: &'a dyn Screen,
    pub browser: &'a dyn Browser,
    pub tui: bool,
    pub place: &'a Place,
}

#[derive(Debug, Default)]
pub struct Global {
    pub data_dir: Option<PathBuf>,
    pub no_start: bool,
    pub tui: bool,
    pub model: Option<String>,
    pub help: bool,
    pub version: bool,
    pub rest: Vec<String>,
}

pub fn parse_global(argv: Vec<OsString>) -> Result<Global, Fail> {
    let mut g = Global::default();
    let mut it = argv.into_iter();
    let mut rest: Vec<OsString> = Vec::new();
    while let Some(a) = it.next() {
        match a.to_str() {
            Some("--data-dir") => {
                let v = it
                    .next()
                    .ok_or_else(|| Fail::usage(t!("--data-dir 뒤에 경로가 필요합니다")))?;
                g.data_dir = Some(v.into());
            }
            Some("--no-start") => g.no_start = true,
            Some("--tui") => g.tui = true,
            Some("--model") => {
                let v = it
                    .next()
                    .ok_or_else(|| Fail::usage(t!("--model 뒤에 모델이 필요합니다")))?;
                g.model = Some(v.to_string_lossy().into_owned());
            }
            Some("--help" | "-h") => g.help = true,
            Some("--version") => g.version = true,
            Some(o) if o.starts_with('-') => {
                return Err(Fail::usage(t!("알 수 없는 전역 옵션: {o}", o = o)));
            }
            _ => {
                rest.push(a);
                rest.extend(it.by_ref());
            }
        }
    }
    g.rest = rest
        .into_iter()
        .map(|a| {
            a.into_string()
                .map_err(|a| Fail::usage(t!("UTF-8이 아닌 인자: {a}", a = a.to_string_lossy())))
        })
        .collect::<Result<_, _>>()?;
    if g.model.is_some() && !g.rest.is_empty() && !g.help {
        return Err(Fail::usage(t!(
            "--model은 터미널 화면(dndr --tui)에만 씁니다. 메시지를 보내는 명령에는 `dndr session send … --model <모델>`을 씁니다"
        )));
    }
    if g.tui && !g.rest.is_empty() && !g.help {
        return Err(Fail::usage(t!(
            "--tui는 인자 없는 dndr에만 씁니다(터미널 화면을 연다)"
        )));
    }
    if g.model.is_some() && !g.tui && !g.help && !g.version {
        return Err(Fail::usage(t!(
            "--model은 터미널 화면(dndr --tui)에만 씁니다. 웹 화면은 아직 메시지를 보내지 않습니다"
        )));
    }
    Ok(g)
}

pub fn main(argv: Vec<OsString>, out: &mut dyn Output) -> u8 {
    match run(argv, out) {
        Ok(()) => 0,
        Err(f) => {
            report_fail(&f, out);
            f.code()
        }
    }
}

pub fn report_fail(f: &Fail, out: &mut dyn Output) {
    out.note(&format!("dndr: {}", f.message()));
    if let Fail::Usage { group, .. } = f {
        let help = match group.and_then(registry::find) {
            Some(g) => registry::help_group(g),
            None => registry::help_all(),
        };
        out.err("\n");
        out.err(&help);
        out.err("\n");
    }
}

fn run(argv: Vec<OsString>, out: &mut dyn Output) -> Result<(), Fail> {
    let g = parse_global(argv)?;
    if let Ok(d) = dendra_core::paths::data_dir(g.data_dir.clone()) {
        dendra_core::lang::init(&d);
    }
    if g.version {
        out.line(&format!("dndr {}", dendra_daemon::VERSION));
        return Ok(());
    }
    if g.help && g.rest.is_empty() {
        out.out(&registry::help_all());
        return Ok(());
    }
    let place = Place::resolve(g.data_dir)?;
    dendra_core::lang::init(&place.data_dir);
    if let Some(w) = &place.warning {
        out.note(&format!("dndr: {w}"));
    }
    let pipe = Arc::new(Pipe::new(place.clone()));
    let launcher: Arc<dyn Launcher> = match pick_launcher(g.no_start, proc::in_dendra_job()) {
        Pick::Never => Arc::new(Never),
        Pick::InTurn => Arc::new(InTurn),
        Pick::Spawn => {
            let exe = std::env::current_exe()
                .map_err(|e| Fail::Other(t!("이 실행 파일의 경로를 알 수 없습니다: {e}", e = e)))?;
            Arc::new(Spawn::new(exe, place.dir().to_path_buf()))
        }
    };
    let auto = AutoStart::new(&*pipe, &*launcher);
    let screen = Terminal {
        daemon: Arc::new(client::Revive::new(pipe.clone(), launcher.clone())),
        model: g.model,
    };
    let choice = browser::Choice::parse(std::env::var_os(browser::ENV).as_deref())?;
    let browser = browser::System::new(choice, place.dir());
    let mut ctx = Ctx {
        out,
        daemon: &auto,
        screen: &screen,
        browser: &browser,
        tui: g.tui,
        place: &place,
    };
    let r = if g.help {
        help(&g.rest[..1], ctx.out)
    } else {
        dispatch(&g.rest, &mut ctx, &*pipe)
    };
    for n in launcher.notices() {
        ctx.out.note(&format!("dndr: {n}"));
    }
    r
}

#[derive(Debug, PartialEq, Eq)]
pub enum Pick {
    Never,
    InTurn,
    Spawn,
}

pub fn pick_launcher(no_start: bool, in_turn: bool) -> Pick {
    if no_start {
        Pick::Never
    } else if in_turn {
        Pick::InTurn
    } else {
        Pick::Spawn
    }
}

pub fn dispatch(args: &[String], ctx: &mut Ctx, without_start: &dyn Daemon) -> Result<(), Fail> {
    let Some((name, rest)) = args.split_first() else {
        return bare(ctx);
    };
    if name == "help" {
        return help(rest, ctx.out);
    }
    let group = registry::find(name)
        .ok_or_else(|| Fail::usage(t!("알 수 없는 대상: {name}", name = name)))?;
    if group.wants_help(rest) || (rest.is_empty() && group.bare == Bare::Help) {
        ctx.out.out(&registry::help_group(group));
        return Ok(());
    }
    let daemon = match group.autostart {
        Autostart::Yes => ctx.daemon,
        Autostart::No => without_start,
    };
    let mut gctx = Ctx {
        out: &mut *ctx.out,
        daemon,
        screen: ctx.screen,
        browser: ctx.browser,
        tui: ctx.tui,
        place: ctx.place,
    };
    (group.run)(rest, &mut gctx).map_err(|f| f.in_group(group.name))
}

fn bare(ctx: &mut Ctx) -> Result<(), Fail> {
    if ctx.tui {
        return tui(ctx);
    }
    web(ctx)
}

fn web(ctx: &mut Ctx) -> Result<(), Fail> {
    let url = match ctx.daemon.request(&Request::WebOpen)? {
        Response::Web { url } => url,
        other => return Err(fail::unexpected(other)),
    };
    let shown = url.split('?').next().unwrap_or(&url);
    match ctx.browser.open(&url)? {
        Opened::Edge(_) => ctx.out.line(&t!(
            "웹 화면을 Edge 창으로 열었습니다: {shown}",
            shown = shown
        )),
        Opened::Default => ctx.out.line(&t!(
            "웹 화면을 기본 브라우저로 열었습니다: {shown}",
            shown = shown
        )),
        Opened::Printed => ctx.out.line(&url),
    }
    Ok(())
}

fn tui(ctx: &mut Ctx) -> Result<(), Fail> {
    if ctx.screen.interactive() {
        ctx.screen.open(crate::ui::Start::Auto)
    } else {
        Err(Fail::usage(t!(
            "터미널이 아니라 터미널 화면(--tui)을 열 수 없습니다. 인자 없는 dndr은 웹 화면을 엽니다. 처음이면 `dndr init`으로 온보딩합니다"
        )))
    }
}

fn help(rest: &[String], out: &mut dyn Output) -> Result<(), Fail> {
    match rest {
        [] => out.out(&registry::help_all()),
        [name] => {
            let g = registry::find(name)
                .ok_or_else(|| Fail::usage(t!("알 수 없는 대상: {name}", name = name)))?;
            out.out(&registry::help_group(g));
        }
        _ => return Err(Fail::usage(t!("사용법: dndr help [<대상>]"))),
    }
    Ok(())
}

struct Terminal {
    daemon: Arc<dyn Daemon>,
    model: Option<String>,
}

impl Screen for Terminal {
    fn interactive(&self) -> bool {
        use std::io::IsTerminal;
        std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
    }

    fn open(&self, start: crate::ui::Start) -> Result<(), Fail> {
        match self.daemon.request(&Request::Ping)? {
            Response::Pong { .. } => {}
            other => return Err(fail::unexpected(other)),
        }
        let options = TurnOptions {
            model: self.model.clone(),
            ..TurnOptions::default()
        };
        let api = Arc::new(client::SharedApi(self.daemon.clone()));
        match crate::ui::run(api, options, start) {
            Ok(()) => Ok(()),
            Err(crate::ui::UiError::NotRunning(m)) => Err(Fail::NoDaemon(m)),
            Err(crate::ui::UiError::Other(m)) => Err(Fail::Other(m)),
        }
    }
}

#[cfg(test)]
mod tests;
