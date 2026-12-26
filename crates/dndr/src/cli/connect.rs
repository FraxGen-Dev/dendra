use dendra_core::proto::{Request, Response};
use dendra_core::t;

use super::args::{self, flag};
use super::fail::unexpected;
use super::registry::{Bare, Command, Group, Section};
use super::{Ctx, Fail};

pub static GROUP: Group = Group {
    name: "connect",
    section: Section::Start,
    about: || t!("있는 회사 지식 저장소 연결"),
    commands: &[Command {
        verb: "",
        usage: || t!("connect <폴더> [--yes]"),
        about: || {
            t!(
                "회사 지식 저장소(git 저장소의 맨 위 폴더)를 연결한다. 카드는 그 안의 board/cards/에 있다. \
                 Dendra로 만든 저장소가 아니면 먼저 알리고, --yes를 줘야 연결한다."
            )
        },
        model: false,
    }],
    bare: Bare::Help,
    autostart: super::registry::Autostart::Yes,
    run,
};

fn parse(a: &[String]) -> Result<Request, Fail> {
    let p = args::parse("connect", a, &[flag("--yes")])?;
    let path = &p.exactly(1, t!("connect <폴더> [--yes]"))?[0];
    Ok(Request::KnowledgeConnect {
        path: args::absolute(path, t!("지식 저장소"))?,
        hr_plan: None,
        anyway: p.flag("--yes"),
    })
}

fn run(a: &[String], ctx: &mut Ctx) -> Result<(), Fail> {
    let req = parse(a)?;
    match ctx.daemon.request(&req)? {
        Response::Knowledge { path: Some(p), .. } => {
            ctx.out.line(&t!("지식 저장소를 연결했습니다: {p}", p = p));
            Ok(())
        }
        Response::ConnectAsk { path } => Err(Fail::Other(format!(
            "{} {}",
            crate::ui::action::connect_ask(&path),
            t!("연결하려면 `--yes`를 붙여 다시 실행하십시오.")
        ))),
        other => Err(unexpected(other)),
    }
}
