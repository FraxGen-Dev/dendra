use dendra_core::proto::hr::HrOp;
use dendra_core::proto::{Request, Response};
use dendra_core::t;

use super::fail::unexpected;
use super::registry::{Bare, Command, Group, Section};
use super::{Ctx, Fail};

pub static GROUP: Group = Group {
    name: "hr",
    section: Section::People,
    about: || t!("두리와 함께 인력계획 세우기"),
    commands: &[
        Command {
            verb: "",
            usage: || t!("hr"),
            about: || t!("인력계획의 낡음 표시와 승인 대기를 본다. 모델을 부르지 않는다."),
            model: false,
        },
        Command {
            verb: "plan",
            usage: || t!("hr plan [--model <모델>] [<메모>]"),
            about: || {
                t!(
                    "두리의 세션을 열어 다시 계획한다. 응답의 변경 목록을 위임 수준에 따라 반영하거나 승인 대기로 둔다."
                )
            },
            model: true,
        },
        Command {
            verb: "approve",
            usage: || t!("hr approve <번호>... [--by <이름>]"),
            about: || t!("승인 대기를 수락한다"),
            model: false,
        },
        Command {
            verb: "reject",
            usage: || t!("hr reject <번호>... [--by <이름>]"),
            about: || t!("승인 대기를 거절한다"),
            model: false,
        },
    ],
    bare: Bare::Run,
    autostart: super::registry::Autostart::Yes,
    run,
};

fn parse(a: &[String]) -> Result<HrOp, Fail> {
    match a.first() {
        Some(v) if !matches!(v.as_str(), "plan" | "approve" | "reject") => {
            Err(Fail::usage(t!("알 수 없는 hr 동작: {v}", v = v)))
        }
        _ => HrOp::from_args(a).map_err(Fail::usage),
    }
}

fn run(a: &[String], ctx: &mut Ctx) -> Result<(), Fail> {
    let op = parse(a)?;
    match ctx.daemon.request(&Request::Hr { op })? {
        Response::Knowledge { hr: Some(t), .. } => {
            ctx.out.line(&t);
            Ok(())
        }
        other => Err(unexpected(other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 인자_없는_hr은_상태이고_옛_status는_없다() {
        assert_eq!(parse(&[]).unwrap(), HrOp::Status);
        let a = vec![
            "approve".to_string(),
            "1".into(),
            "--by".into(),
            "대표".into(),
        ];
        assert_eq!(
            parse(&a).unwrap(),
            HrOp::Decide {
                approve: true,
                items: vec![1],
                by: Some("대표".into())
            }
        );
        assert_eq!(parse(&["status".into()]).unwrap_err().code(), 2);
        assert_eq!(parse(&["approve".into()]).unwrap_err().code(), 2);
        assert_eq!(
            parse(&["plan".into(), "--by".into(), "x".into()])
                .unwrap_err()
                .code(),
            2
        );
        assert!(GROUP.calls_model("plan"));
        assert!(!GROUP.calls_model("approve"));
    }
}
