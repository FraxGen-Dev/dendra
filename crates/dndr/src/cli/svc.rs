use dendra_core::proto::{Request, Response};
use dendra_core::t;

use super::args::{self, flag, value};
use super::client::Daemon;
use super::fail::unexpected;
use super::output::Output;
use super::registry::{Bare, Command, Group, Section};
use super::{Ctx, Fail, render};

pub static GROUP: Group = Group {
    name: "svc",
    section: Section::Work,
    about: || t!("서비스와 코드 저장소"),
    commands: &[
        Command {
            verb: "add",
            usage: || t!("svc add <이름> <저장소 경로>"),
            about: || {
                t!(
                    "서비스와 코드 저장소(git 작업 트리)를 잇는다. 이미 있으면 경로를 바꾼다(저장소를 옮긴 경우).\n\
                    이 서비스의 카드는 진행으로 옮기거나 카드 세션을 열 때 자기 worktree와 브랜치를 받는다:\n\
                    <데이터 폴더>\\worktrees\\<서비스>\\<번호>-<제목>, 브랜치 dendra/<번호>-<제목>.\n\
                    카드가 완료, 취소, 종료되면 worktree를 정리한다. 커밋하지 않은 변경이나 부모 브랜치에 없는\n\
                    커밋이 있으면 남기고 알린다. 기본 브랜치에 합치지는 않는다."
                )
            },
            model: false,
        },
        Command {
            verb: "list",
            usage: || t!("svc list [--json]"),
            about: || t!("서비스와 코드 저장소 목록"),
            model: false,
        },
        Command {
            verb: "end",
            usage: || t!("svc end <서비스> [--feature <기능>] --by <승인자> [--yes]"),
            about: || {
                t!(
                    "서비스(또는 그 기능)가 종료되어 그 아래 열린 카드를 모두 종료로 옮기고 한 번에 커밋한다.\n\
                    --yes가 없으면 종료될 카드만 보여 주고 아무것도 바꾸지 않는다.\n\
                    카드마다 원래 상태와 승인한 쪽을 기록에 남긴다. 서비스의 overview.md는 바꾸지 않는다."
                )
            },
            model: false,
        },
    ],
    bare: Bare::Help,
    autostart: super::registry::Autostart::Yes,
    run,
};

#[derive(Debug)]
enum Cmd {
    Add(Request),
    List(bool),
    End(Request),
}

fn parse(a: &[String]) -> Result<Cmd, Fail> {
    let (verb, rest) = a
        .split_first()
        .ok_or_else(|| Fail::usage(t!("svc 뒤에 동작이 필요합니다")))?;
    match verb.as_str() {
        "add" => {
            let p = args::parse("svc add", rest, &[])?;
            let pos = p.exactly(2, t!("svc add <이름> <저장소 경로>"))?;
            let repo = args::absolute(&pos[1], t!("저장소"))?;
            dendra_core::paths::local_folder(&repo).map_err(Fail::usage)?;
            Ok(Cmd::Add(Request::ServiceAdd {
                name: pos[0].clone(),
                repo,
            }))
        }
        "list" => {
            let p = args::parse("svc list", rest, &[flag("--json")])?;
            p.exactly(0, t!("svc list [--json]"))?;
            Ok(Cmd::List(p.flag("--json")))
        }
        "end" => {
            let p = args::parse(
                "svc end",
                rest,
                &[value("--feature"), value("--by"), flag("--yes")],
            )?;
            let service = &p.exactly(
                1,
                t!("svc end <서비스> [--feature <기능>] --by <승인자> [--yes]"),
            )?[0];
            let by = p.value("--by").ok_or_else(|| {
                Fail::usage(t!("svc end에는 승인한 쪽이 필요합니다: --by <승인자>"))
            })?;
            Ok(Cmd::End(Request::ServiceEnd {
                service: service.clone(),
                feature: p.value("--feature"),
                by,
                yes: p.flag("--yes"),
            }))
        }
        other => Err(Fail::usage(t!(
            "알 수 없는 svc 동작: {other}",
            other = other
        ))),
    }
}

fn run(a: &[String], ctx: &mut Ctx) -> Result<(), Fail> {
    execute(parse(a)?, ctx.daemon, ctx.out)
}

fn execute(cmd: Cmd, daemon: &dyn Daemon, out: &mut dyn Output) -> Result<(), Fail> {
    match cmd {
        Cmd::Add(req) => match daemon.request(&req)? {
            Response::Services { services, notices } => {
                for s in &services {
                    out.line(&t!(
                        "서비스 {name}의 코드 저장소: {repo}",
                        name = s.name,
                        repo = s.repo
                    ));
                }
                for n in &notices {
                    out.note(n);
                }
                Ok(())
            }
            other => Err(unexpected(other)),
        },
        Cmd::List(json) => match daemon.request(&Request::ServiceList)? {
            Response::Services { services, .. } => {
                out.show(json, services.as_slice(), render::services)
            }
            other => Err(unexpected(other)),
        },
        Cmd::End(req) => match daemon.request(&req)? {
            Response::EndPreview { scope, cards } => {
                if cards.is_empty() {
                    out.line(&t!(
                        "{scope}에 종료로 옮길 열린 카드가 없습니다.",
                        scope = scope
                    ));
                } else {
                    out.line(&t!(
                        "{scope}을(를) 종료하면 다음 열린 카드 {n}개가 종료됩니다:",
                        scope = scope,
                        n = cards.len()
                    ));
                    for c in &cards {
                        out.line(&format!("  {}", render::card_line(c)));
                    }
                }
                out.line(t!(
                    "아직 아무것도 바꾸지 않았습니다. 실행하려면 같은 명령에 --yes를 붙이십시오."
                ));
                Ok(())
            }
            Response::CardChange { change } => {
                if change.cards.is_empty() {
                    out.line(t!("종료로 옮길 열린 카드가 없습니다."));
                }
                out.line(t!(
                    "서비스의 overview.md 단계는 바꾸지 않았습니다. 필요하면 직접 고치십시오."
                ));
                render::change(&change, false, out)
            }
            other => Err(unexpected(other)),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::output::Captured;
    use crate::cli::tests::Fake;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn 네트워크_경로의_서비스는_받지_않는다() {
        for repo in [r"\\server\share\repo", r"\\.\C:\Windows"] {
            assert_eq!(
                parse(&s(&["add", "쇼핑", repo])).unwrap_err().code(),
                2,
                "{repo}"
            );
        }
        assert!(parse(&s(&["add", "쇼핑", r"C:\work\shop"])).is_ok());
    }

    #[test]
    fn 종료는_승인자가_없으면_사용법_오류이고_yes가_없으면_미리보기만_한다() {
        assert_eq!(parse(&s(&["end", "예약 웹"])).unwrap_err().code(), 2);
        let fake = Fake::new(|req| match req {
            Request::ServiceEnd { yes: false, .. } => Ok(Response::EndPreview {
                scope: "서비스 예약 웹".into(),
                cards: vec![crate::cli::tests::card(2, "열린 카드")],
            }),
            r => panic!("{r:?}"),
        });
        let mut out = Captured::default();
        let cmd = parse(&s(&["end", "예약 웹", "--by", "대표"])).unwrap();
        execute(cmd, &fake, &mut out).unwrap();
        assert!(
            out.out.contains("열린 카드 1개가 종료됩니다"),
            "{}",
            out.out
        );
        assert!(out.out.contains("아직 아무것도 바꾸지 않았습니다"));
    }
}
