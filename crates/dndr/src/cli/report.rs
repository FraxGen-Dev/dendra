use dendra_core::proto::{Request, Response};
use dendra_core::t;

use super::args::{self, flag, value};
use super::fail::unexpected;
use super::registry::{Bare, Command, Group, Section};
use super::{Ctx, Fail};

pub static GROUP: Group = Group {
    name: "report",
    section: Section::Records,
    about: || t!("진척 보고"),
    commands: &[Command {
        verb: "",
        usage: || {
            t!("report [--since <YYYY-MM-DD>] [--until <YYYY-MM-DD>] [--service <서비스>] [--json]")
        },
        about: || {
            t!(
                "진척 보고. 카드 파일과 작업 대장에서만 세고 모델을 부르지 않는다. 퍼센트는 쓰지 않는다.\n\
                순서: 1) 사람의 결정이 필요한 것 2) 서비스별 움직인 카드 3) 비용.\n\
                기간은 지역 날짜로 양 끝을 포함하고, 없으면 오늘까지 7일이다.\n\
                --service는 그 서비스의 카드와 그 카드 노드로 이은 대장 줄만 센다."
            )
        },
        model: false,
    }],
    bare: Bare::Run,
    autostart: super::registry::Autostart::Yes,
    run,
};

fn parse(a: &[String]) -> Result<(Request, bool), Fail> {
    let p = args::parse(
        "report",
        a,
        &[
            value("--since"),
            value("--until"),
            value("--service"),
            flag("--json"),
        ],
    )?;
    if let Some(x) = p.positional.first() {
        return Err(Fail::usage(t!("report의 알 수 없는 인자: {x}", x = x)));
    }
    Ok((
        Request::Report {
            since: p.value("--since"),
            until: p.value("--until"),
            service: p.value("--service"),
        },
        p.flag("--json"),
    ))
}

fn run(a: &[String], ctx: &mut Ctx) -> Result<(), Fail> {
    let (req, json) = parse(a)?;
    match ctx.daemon.request(&req)? {
        Response::Report { report } => ctx.out.show(json, &*report, |r, out| out.out(&r.to_text())),
        other => Err(unexpected(other)),
    }
}
