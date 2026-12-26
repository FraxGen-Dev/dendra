use dendra_core::proto::{Request, Response};
use dendra_core::t;

use super::args;
use super::fail::unexpected;
use super::registry::{Autostart, Bare, Command, Group, Section};
use super::{Ctx, Fail};

pub static GROUP: Group = Group {
    name: "find",
    section: Section::Records,
    about: || t!("회사 지식 찾기"),
    commands: &[Command {
        verb: "",
        usage: || t!("find [<말>…]"),
        about: || {
            t!(
                "수첩, 해 본 일, 끝낸 일, 정한 것, 하는 법, 규칙에서 한 번에 찾는다(읽기만, 20줄까지).\n\
                말마다 따로 견주므로 문장도, 같은 뜻의 다른 말 여럿도 넣는다. 부탁에 일이 여럿이면 일마다 물음 하나와 다른 말 둘을 한 번에 넣는다. 말이 없으면 끝낸 일을 새 것부터 보인다."
            )
        },
        model: false,
    }],
    bare: Bare::Run,
    autostart: Autostart::Yes,
    run,
};

fn run(a: &[String], ctx: &mut Ctx) -> Result<(), Fail> {
    let p = args::parse("find", a, &[])?;
    let words = p.positional.to_vec();
    match ctx.daemon.request(&Request::Find { words })? {
        Response::CardFound { lines } => {
            lines.iter().for_each(|l| ctx.out.line(l));
            Ok(())
        }
        other => Err(unexpected(other)),
    }
}
