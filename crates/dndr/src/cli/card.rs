use dendra_core::proto::{Request, Response};
use dendra_core::t;

use super::args::{self, flag, many, value};
use super::client::Daemon;
use super::fail::unexpected;
use super::output::Output;
use super::registry::{Bare, Command, Group, Section};
use super::{Ctx, Fail, render};

pub static GROUP: Group = Group {
    name: "card",
    section: Section::Work,
    about: || t!("카드(일 하나)"),
    commands: &[
        Command {
            verb: "new",
            usage: || {
                t!(
                    "card new --title <제목> [--service <서비스>] [--feature <기능>] [--role <담당 역할>]\n\
                    \x20         [--condition <완료 조건>]... [--requester <요청자>] [--send] [--json]"
                )
            },
            about: || {
                t!(
                    "카드를 만들고 지식 저장소에 커밋한다. 번호는 자동으로 붙는다.\n\
                    --condition은 여러 번 줄 수 있다. 요청자가 없으면 이 PC의 사용자다.\n\
                    --send는 카드의 작업 대화를 열고 제목을 첫 메시지로 보낸다(모델을 부른다. 웹 화면의\n\
                    \"만들고 시키기\"와 같다). 턴이 끝날 때까지 기다리고 답을 출력한다."
                )
            },
            model: false,
        },
        Command {
            verb: "list",
            usage: || t!("card list [--state <상태>] [--json]"),
            about: || {
                t!(
                    "카드 목록. 상태: 대기, 진행, 검토, 막힘, 완료, 취소, 종료\n\
                     영어 낱말(waiting, doing, review, blocked, done, canceled, ended)도 받는다."
                )
            },
            model: false,
        },
        Command {
            verb: "show",
            usage: || t!("card show <번호> [--json]"),
            about: || t!("카드 하나(완료 조건, 기록 포함)"),
            model: false,
        },
        Command {
            verb: "find",
            usage: || t!("card find [<낱말>…]"),
            about: || {
                t!("끝낸 일을 새 것부터 보인다. 낱말을 붙이면 제목, 결과, 조건, 기록에서 찾는다")
            },
            model: false,
        },
        Command {
            verb: "move",
            usage: || {
                t!(
                    "card move <번호> <상태> [--by <누구>] [--reason <사유>] [--waiting <기다리는 것>]"
                )
            },
            about: || {
                t!(
                    "상태를 옮기고 커밋한다. 흐름 규칙(board/flow.md)을 어기면 이유와 함께 거절한다.\n\
                    \x20 진행: 완료 조건이 있어야 한다. --by는 작업한 쪽으로 적는다.\n\
                    \x20 검토: 완료 조건을 모두 체크해야 한다. 작업한 쪽 기록이 없으면 --by가 필요하다.\n\
                    \x20 완료: --by(확인한 쪽)가 작업한 쪽이 아니어야 한다(다른 세션이나 사람).\n\
                    \x20 막힘: --waiting이 필요하다.  취소: --reason과 --by(승인한 쪽)가 필요하다.\n\
                    \x20 종료는 고를 수 없다(dndr svc end). 닫힌 카드(완료, 취소, 종료)는 다시 열지 않는다.\n\
                    --by는 사람 이름이나 `노드 <id>`다.\n\
                    상태는 영어 낱말(waiting, doing, review, blocked, done, canceled, ended)도 받는다."
                )
            },
            model: false,
        },
        Command {
            verb: "check",
            usage: || t!("card check <번호> <조건 번호> [--undo]"),
            about: || t!("완료 조건 하나를 체크한다(--undo는 체크를 푼다). 조건 번호는 1부터다."),
            model: false,
        },
        Command {
            verb: "propose",
            usage: || t!("card propose <번호> <조건>..."),
            about: || {
                t!(
                    "완료 조건이 빈 카드에 조건을 제안한다(조건마다 인자 하나). 카드 파일은 바꾸지 않는다.\n\
                    웹 화면이 제안을 보이고, 사람이 받아들이면 카드의 완료 조건이 된다.\n\
                    에이전트 턴 안에서는 그 카드를 작업하는 쪽만 제안할 수 있다."
                )
            },
            model: false,
        },
        Command {
            verb: "save",
            usage: || t!("card save <한 줄>"),
            about: || {
                t!(
                    "에이전트가 일하는 중에만: 그 카드 작업 폴더에 남은 파일을 커밋한다(비밀 같은 파일과 큰 파일은\n\
                     남긴다). 올리거나 합치지 않는다."
                )
            },
            model: false,
        },
        Command {
            verb: "note",
            usage: || t!("card note <번호> <글> [--by <누구>]"),
            about: || {
                t!(
                    "카드 기록에 한 줄을 더하고 커밋한다. 검토 세션은 검토 결과를 이것으로 적는다.\n\
                    에이전트 턴 안에서는 그 카드의 검토 세션만 적을 수 있고, 적은 쪽은 그 노드다."
                )
            },
            model: false,
        },
        Command {
            verb: "open",
            usage: || t!("card open <번호> [--cwd <폴더>]"),
            about: || {
                t!(
                    "카드 노드를 만들거나 찾아 세션을 붙이고 노드 id를 출력한다. 모델은 부르지 않는다.\n\
                    코드 저장소가 이어진 서비스의 카드는 카드별 worktree를 만들고(없으면) 그 폴더에서 일한다.\n\
                    그 밖에는 --cwd, 없으면 지식 저장소 폴더다. 일은 dndr session send, 갈라 쓰기는\n\
                    dndr session fork로 한다."
                )
            },
            model: false,
        },
        Command {
            verb: "review",
            usage: || t!("card review <번호> [--new] [--role <역할>]"),
            about: || {
                t!(
                    "검토 중인 카드의 검토 세션을 열고 노드 id를 출력한다. 모델은 부르지 않는다.\n\
                    카드 노드 아래 새 노드를 만들고(작업 세션을 fork하지 않는다) 카드의 작업 폴더(worktree)로\n\
                    새 세션을 붙인다. 카드 파일의 `검토 세션` 칸과 기록에 적고 커밋한다. 이 노드는 작업한 쪽이\n\
                    아니라 완료를 확인할 수 있다. 이미 연 검토 세션이 있으면 그것을 쓰고, --new면 새로 연다.\n\
                    --role은 검토 세션이 맡을 역할이다. 검토 세션은 역할과 상관없이 읽기만이고, 그 역할이\n\
                    팀장급(역할 파일의 `- 급: 팀장`)이거나 기본 세 역할이면 완료 조건도 체크한다. 맡은 역할이 다르면\n\
                    새로 연다. 역할은 세션 안에서 바꾸지 못한다."
                )
            },
            model: false,
        },
        Command {
            verb: "cleanup",
            usage: || t!("card cleanup <번호>"),
            about: || {
                t!("닫힌 카드의 남겨 둔 worktree를 다시 정리해 본다(브랜치를 합치거나 버린 뒤)")
            },
            model: false,
        },
        Command {
            verb: "assign",
            usage: || t!("card assign <번호> [--to <사람>] [--by <누구>] [--note <남길 말>]"),
            about: || {
                t!(
                    "카드를 맡을 사람을 정하거나 넘긴다. --to가 없으면 맡은 사람을 비운다.\n\
                    --note는 넘기며 남길 말이고 카드의 댓글로 남는다. 에이전트 턴 안에서는 하지 못한다."
                )
            },
            model: false,
        },
        Command {
            verb: "comment",
            usage: || t!("card comment <번호> <글> [--by <누구>]"),
            about: || {
                t!(
                    "카드에 댓글을 단다. 댓글은 파일 하나씩이라 여럿이 함께 달아도 겹치지 않는다.\n\
                    에이전트 턴 안에서는 하지 못한다(에이전트는 카드 기록을 쓴다)."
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
    New(Request, bool, bool),
    List(Option<String>, bool),
    Show(u32, bool),
    Find(String),
    Move(Request),
    Check(Request),
    Note(Request),
    Propose(Request),
    Open(u32, Option<String>),
    Review(u32, bool, Option<String>),
    Cleanup(u32),
    Assign(Request),
    Comment(Request),
}

fn known_state(s: &str) -> Result<(), Fail> {
    match dendra_core::board::State::parse(s) {
        Some(_) => Ok(()),
        None => Err(Fail::usage(t!(
            "알 수 없는 상태입니다: '{s}'. 대기, 진행, 검토, 막힘, 완료, 취소, 종료 중 하나입니다.",
            s = s
        ))),
    }
}

fn parse(a: &[String]) -> Result<Cmd, Fail> {
    let (verb, rest) = a
        .split_first()
        .ok_or_else(|| Fail::usage(t!("card 뒤에 동작이 필요합니다")))?;
    match verb.as_str() {
        "new" => {
            let p = args::parse(
                "card new",
                rest,
                &[
                    value("--title"),
                    value("--service"),
                    value("--feature"),
                    value("--role"),
                    many("--condition"),
                    value("--requester"),
                    flag("--send"),
                    flag("--json"),
                ],
            )?;
            p.exactly(0, t!("card new --title <제목> …"))?;
            let title = p
                .value("--title")
                .ok_or_else(|| Fail::usage(t!("--title이 필요합니다")))?;
            Ok(Cmd::New(
                Request::CardNew {
                    title,
                    service: p.value("--service"),
                    feature: p.value("--feature"),
                    role: p.value("--role"),
                    conditions: p.values("--condition"),
                    body: None,
                    requester: p.value("--requester"),
                },
                p.flag("--json"),
                p.flag("--send"),
            ))
        }
        "list" => {
            let p = args::parse("card list", rest, &[value("--state"), flag("--json")])?;
            p.exactly(0, t!("card list [--state <상태>] [--json]"))?;
            let state = p.value("--state");
            if let Some(s) = &state {
                known_state(s)?;
            }
            Ok(Cmd::List(state, p.flag("--json")))
        }
        "show" => {
            let p = args::parse("card show", rest, &[flag("--json")])?;
            let n = &p.exactly(1, t!("card show <번호> [--json]"))?[0];
            Ok(Cmd::Show(args::card_number(n)?, p.flag("--json")))
        }
        "find" => {
            let p = args::parse("card find", rest, &[])?;
            Ok(Cmd::Find(p.positional.join(" ")))
        }
        "move" => {
            let p = args::parse(
                "card move",
                rest,
                &[value("--by"), value("--reason"), value("--waiting")],
            )?;
            let pos = p.exactly(2, t!("card move <번호> <상태> [--by <누구>] …"))?;
            known_state(&pos[1])?;
            Ok(Cmd::Move(Request::CardMove {
                number: args::card_number(&pos[0])?,
                to: pos[1].clone(),
                by: p.value("--by"),
                reason: p.value("--reason"),
                waiting: p.value("--waiting"),
            }))
        }
        "check" => {
            let p = args::parse("card check", rest, &[flag("--undo")])?;
            let pos = p.exactly(2, t!("card check <번호> <조건 번호> [--undo]"))?;
            let index = pos[1]
                .parse::<usize>()
                .map_err(|_| Fail::usage(t!("조건 번호는 숫자여야 합니다: {s}", s = pos[1])))?;
            Ok(Cmd::Check(Request::CardCheck {
                number: args::card_number(&pos[0])?,
                index,
                undo: p.flag("--undo"),
                seen: None,
                by: None,
            }))
        }
        "propose" => {
            let p = args::parse("card propose", rest, &[])?;
            let (n, conds) = p
                .positional
                .split_first()
                .filter(|(_, c)| !c.is_empty())
                .ok_or_else(|| {
                    Fail::usage(t!(
                        "사용법: dndr {usage}",
                        usage = t!("card propose <번호> <조건>...")
                    ))
                })?;
            Ok(Cmd::Propose(Request::CardPropose {
                number: args::card_number(n)?,
                conditions: conds.to_vec(),
            }))
        }
        "save" => {
            let p = args::parse("card save", rest, &[])?;
            let message = &p.exactly(1, t!("card save <한 줄>"))?[0];
            Ok(Cmd::Note(Request::CardSave {
                message: message.clone(),
                node: None,
            }))
        }
        "note" => {
            let p = args::parse("card note", rest, &[value("--by")])?;
            let pos = p.exactly(2, t!("card note <번호> <글> [--by <누구>]"))?;
            Ok(Cmd::Note(Request::CardNote {
                number: args::card_number(&pos[0])?,
                text: pos[1].clone(),
                by: p.value("--by"),
            }))
        }
        "open" => {
            let p = args::parse("card open", rest, &[value("--cwd")])?;
            let n = &p.exactly(1, t!("card open <번호> [--cwd <폴더>]"))?[0];
            let cwd = match p.value("--cwd") {
                Some(c) => Some(args::absolute(&c, t!("작업 폴더"))?),
                None => None,
            };
            Ok(Cmd::Open(args::card_number(n)?, cwd))
        }
        "review" => {
            let p = args::parse("card review", rest, &[flag("--new"), value("--role")])?;
            let n = &p.exactly(1, t!("card review <번호> [--new] [--role <역할>]"))?[0];
            Ok(Cmd::Review(
                args::card_number(n)?,
                p.flag("--new"),
                p.value("--role"),
            ))
        }
        "cleanup" => {
            let p = args::parse("card cleanup", rest, &[])?;
            let n = &p.exactly(1, t!("card cleanup <번호>"))?[0];
            Ok(Cmd::Cleanup(args::card_number(n)?))
        }
        "assign" => {
            let p = args::parse(
                "card assign",
                rest,
                &[value("--to"), value("--by"), value("--note")],
            )?;
            let n = &p.exactly(
                1,
                t!("card assign <번호> [--to <사람>] [--by <누구>] [--note <남길 말>]"),
            )?[0];
            Ok(Cmd::Assign(Request::CardAssign {
                number: args::card_number(n)?,
                to: p.value("--to"),
                by: p.value("--by"),
                note: p.value("--note"),
            }))
        }
        "comment" => {
            let p = args::parse("card comment", rest, &[value("--by")])?;
            let pos = p.exactly(2, t!("card comment <번호> <글> [--by <누구>]"))?;
            Ok(Cmd::Comment(Request::CardComment {
                number: args::card_number(&pos[0])?,
                body: pos[1].clone(),
                by: p.value("--by"),
            }))
        }
        other => Err(Fail::usage(t!(
            "알 수 없는 card 동작: {other}",
            other = other
        ))),
    }
}

fn run(a: &[String], ctx: &mut Ctx) -> Result<(), Fail> {
    execute(parse(a)?, ctx.daemon, ctx.out)
}

fn execute(cmd: Cmd, daemon: &dyn Daemon, out: &mut dyn Output) -> Result<(), Fail> {
    match cmd {
        Cmd::New(req, json, send) => {
            let title = match &req {
                Request::CardNew { title, .. } => title.clone(),
                _ => String::new(),
            };
            let number = match daemon.request(&req)? {
                Response::CardChange { change } => {
                    if !json && let Some(c) = change.cards.first() {
                        out.line(&t!(
                            "카드 {no}을(를) 만들었습니다: {file}",
                            no = format!("{:03}", c.number),
                            file = c.file
                        ));
                    }
                    if send {
                        render::notices(&change, out);
                        render::created_commit(&change, out);
                    } else {
                        render::created(&change, json, out)?;
                    }
                    change.cards.first().map(|c| c.number)
                }
                other => return Err(unexpected(other)),
            };
            match (send, number) {
                (false, _) => Ok(()),
                (true, None) => Err(Fail::Other(
                    t!("카드를 만들었지만 번호를 받지 못해 일을 보내지 않았습니다.").into(),
                )),
                (true, Some(number)) => send_first(daemon, number, &title, json, out),
            }
        }
        Cmd::List(state, json) => match daemon.request(&Request::CardList { state })? {
            Response::Cards {
                cards, problems, ..
            } => {
                out.show(json, cards.as_slice(), render::cards)?;
                for p in &problems {
                    out.note(&t!("dndr: 읽지 못한 카드: {p}", p = p));
                }
                Ok(())
            }
            other => Err(unexpected(other)),
        },
        Cmd::Show(number, json) => match daemon.request(&Request::CardShow { number })? {
            Response::Card { card } => out.show(json, &*card, render::card),
            other => Err(unexpected(other)),
        },
        Cmd::Find(word) => match daemon.request(&Request::CardFind { word })? {
            Response::CardFound { lines } => {
                if lines.is_empty() {
                    out.line(t!("끝낸 일에서 찾지 못했습니다."));
                }
                for l in &lines {
                    out.line(l);
                }
                Ok(())
            }
            other => Err(unexpected(other)),
        },
        Cmd::Move(req)
        | Cmd::Check(req)
        | Cmd::Note(req)
        | Cmd::Propose(req)
        | Cmd::Assign(req)
        | Cmd::Comment(req) => match daemon.request(&req)? {
            Response::CardChange { change } => render::change(&change, false, out),
            other => Err(unexpected(other)),
        },
        Cmd::Open(number, cwd) => match daemon.request(&Request::CardSession { number, cwd })? {
            Response::CardSession { node, change } => {
                out.line(&node.id.to_string());
                render::notices(&change, out);
                out.note(&t!(
                    "카드 {no}: 노드 {node}, 세션 {session}, 작업 폴더 {cwd}{worktree}. 일은 `dndr session send {node} <메시지>`로 합니다.",
                    no = format!("{number:03}"),
                    node = node.id,
                    session = node.native_session_id.as_deref().unwrap_or("?"),
                    cwd = node.cwd.as_deref().unwrap_or("?"),
                    worktree = node
                        .worktree
                        .as_deref()
                        .map(|w| format!(", worktree {w}"))
                        .unwrap_or_default()
                ));
                render::commit(&change, out)
            }
            other => Err(unexpected(other)),
        },
        Cmd::Review(number, fresh, role) => {
            match daemon.request(&Request::CardReview {
                number,
                fresh,
                role,
            })? {
                Response::CardSession { node, change } => {
                    out.line(&node.id.to_string());
                    render::notices(&change, out);
                    out.note(&t!(
                        "카드 {no}의 검토 세션: 노드 {node}(카드 노드 {parent} 아래, fork 아님), 세션 {session}, 작업 폴더 {cwd}. \
                         검토는 `dndr session send {node} <메시지>`로 시키고, 확인했으면 \
                         `dndr card move {number} 완료 --by \"노드 {node}\"`로 옮깁니다.",
                        no = format!("{number:03}"),
                        number = number,
                        node = node.id,
                        parent = node.parent_id.map(|p| p.to_string()).unwrap_or_else(|| "?".into()),
                        session = node.native_session_id.as_deref().unwrap_or("?"),
                        cwd = node.cwd.as_deref().unwrap_or("?")
                    ));
                    render::commit(&change, out)
                }
                other => Err(unexpected(other)),
            }
        }
        Cmd::Cleanup(number) => match daemon.request(&Request::CardCleanup { number })? {
            Response::CardChange { change } => {
                render::notices(&change, out);
                Ok(())
            }
            other => Err(unexpected(other)),
        },
    }
}

fn send_first(
    daemon: &dyn Daemon,
    number: u32,
    text: &str,
    json: bool,
    out: &mut dyn Output,
) -> Result<(), Fail> {
    let node = match daemon.request(&Request::CardSession { number, cwd: None })? {
        Response::CardSession { node, change } => {
            render::notices(&change, out);
            node.id
        }
        other => return Err(unexpected(other)),
    };
    if !json {
        out.note(&t!(
            "카드 {no}의 작업 대화(노드 {node})에 첫 메시지를 보냅니다.",
            no = format!("{number:03}"),
            node = node
        ));
    }
    match daemon.request(&Request::SessionSend {
        node_id: node,
        message: text.to_string(),
        options: Default::default(),
    })? {
        Response::Turn { report } => super::session::turn(&report, json, out),
        other => Err(unexpected(other)),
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
    fn 새_카드는_조건을_여러_번_받고_제목이_없으면_사용법_오류다() {
        let cmd = parse(&s(&[
            "new",
            "--title",
            "한글 제목",
            "--condition",
            "첫째",
            "--condition",
            "둘째",
            "--json",
        ]))
        .unwrap();
        let Cmd::New(Request::CardNew { conditions, .. }, true, false) = cmd else {
            panic!("{cmd:?}");
        };
        assert_eq!(conditions, ["첫째", "둘째"]);
        assert_eq!(parse(&s(&["new"])).unwrap_err().code(), 2);
        assert_eq!(parse(&s(&["move", "1"])).unwrap_err().code(), 2);
        assert_eq!(parse(&s(&["session", "1"])).unwrap_err().code(), 2);
        assert_eq!(parse(&s(&["reviews", "1"])).unwrap_err().code(), 2);
        assert_eq!(parse(&s(&["review"])).unwrap_err().code(), 2);
        assert_eq!(parse(&s(&["review", "1", "2"])).unwrap_err().code(), 2);
        assert!(matches!(
            parse(&s(&["review", "7"])).unwrap(),
            Cmd::Review(7, false, None)
        ));
        assert!(matches!(
            parse(&s(&["review", "7", "--new"])).unwrap(),
            Cmd::Review(7, true, None)
        ));
        assert!(matches!(
            parse(&s(&["review", "7", "--role", "개발 리드"])).unwrap(),
            Cmd::Review(7, false, Some(r)) if r == "개발 리드"
        ));
    }

    #[test]
    fn 모르는_상태는_2이고_빈_목록은_말이_있다() {
        assert_eq!(parse(&s(&["list", "--state", "xx"])).unwrap_err().code(), 2);
        assert_eq!(parse(&s(&["move", "3", "bogus"])).unwrap_err().code(), 2);
        let mut out = crate::cli::output::Captured::default();
        crate::cli::render::cards(&[], &mut out);
        assert!(out.out.contains("카드가 없습니다"), "{}", out.out);
    }

    #[test]
    fn 카드_열기는_상대_경로를_절대_경로로_바꿔_보낸다() {
        let Cmd::Open(7, Some(cwd)) = parse(&s(&["open", "7", "--cwd", r"작업 폴더\가"])).unwrap()
        else {
            panic!()
        };
        assert!(std::path::Path::new(&cwd).is_absolute(), "{cwd}");
        assert!(cwd.ends_with(r"작업 폴더\가"), "{cwd}");
    }

    #[test]
    fn 목록은_가짜_데몬의_카드를_글과_json으로_낸다() {
        let fake = Fake::new(|req| match req {
            Request::CardList { state } => {
                assert_eq!(state.as_deref(), Some("검토"));
                Ok(Response::Cards {
                    cards: vec![crate::cli::tests::card(3, "검토 카드")],
                    problems: vec!["999-깨진.md: 상태 없음".into()],
                    unrecorded: 0,
                })
            }
            r => panic!("{r:?}"),
        });
        let mut out = Captured::default();
        execute(Cmd::List(Some("검토".into()), false), &fake, &mut out).unwrap();
        assert!(out.out.starts_with("003 [검토] 검토 카드"), "{}", out.out);
        assert!(
            out.err.contains("읽지 못한 카드: 999-깨진.md"),
            "{}",
            out.err
        );
        let mut out = Captured::default();
        execute(Cmd::List(Some("검토".into()), true), &fake, &mut out).unwrap();
        let v: serde_json::Value = serde_json::from_str(&out.out).unwrap();
        assert_eq!(v[0]["number"], 3);
    }

    #[test]
    fn 새_카드는_커밋하지_못해도_성공이고_경고를_낸다() {
        use dendra_core::board::Change;
        let fake = Fake::new(|req| match req {
            Request::CardNew { .. } => Ok(Response::CardChange {
                change: Box::new(Change {
                    cards: vec![crate::cli::tests::card(12, "공지")],
                    commit_error: Some("index.lock: File exists".into()),
                    ..Change::none()
                }),
            }),
            r => panic!("{r:?}"),
        });
        let mut out = Captured::default();
        execute(
            parse(&s(&["new", "--title", "공지"])).unwrap(),
            &fake,
            &mut out,
        )
        .unwrap();
        assert!(out.out.contains("012"), "{}", out.out);
        assert!(
            out.err.contains("경고") && out.err.contains("index.lock"),
            "{}",
            out.err
        );
    }

    #[test]
    fn 만들고_시키기는_카드_대화에_제목을_첫_메시지로_보낸다() {
        use dendra_core::board::Change;
        let title = r"휴무 공지 써줘 C:\공유 폴더";
        assert!(matches!(
            parse(&s(&["new", "--title", title])).unwrap(),
            Cmd::New(_, false, false)
        ));
        let cmd = parse(&s(&[
            "new",
            "--title",
            title,
            "--condition",
            "공지가 있다",
            "--send",
        ]))
        .unwrap();
        assert!(matches!(cmd, Cmd::New(_, false, true)));
        let fake = Fake::new(|req| match req {
            Request::CardNew { .. } => Ok(Response::CardChange {
                change: Box::new(Change {
                    cards: vec![crate::cli::tests::card(12, "휴무 공지 써줘")],
                    ..Change::none()
                }),
            }),
            Request::CardSession { number, cwd } => {
                assert_eq!((*number, cwd.as_deref()), (12, None));
                let mut node = dendra_core::store::Node {
                    id: 40,
                    parent_id: None,
                    kind: "card".into(),
                    title: "카드 012".into(),
                    provider: None,
                    native_session_id: None,
                    fork_point: None,
                    cwd: None,
                    worktree: None,
                    stage: None,
                    status: None,
                    created_at: "2026-12-21T00:00:00Z".into(),
                    last_used_at: None,
                };
                node.provider = Some("claude".into());
                Ok(Response::CardSession {
                    node: Box::new(node),
                    change: Box::new(Change::none()),
                })
            }
            Request::SessionSend {
                node_id, message, ..
            } => {
                assert_eq!(*node_id, 40);
                let mut report = crate::cli::tests::turn_report();
                report.node_id = 40;
                report.text = format!("받았습니다: {message}");
                Ok(Response::Turn {
                    report: Box::new(report),
                })
            }
            r => panic!("{r:?}"),
        });
        let mut out = Captured::default();
        execute(cmd, &fake, &mut out).unwrap();
        assert!(out.out.contains("카드 012를 만들었습니다"), "{}", out.out);
        assert!(
            out.out.contains(&format!("받았습니다: {title}")),
            "{}",
            out.out
        );
        assert!(out.err.contains("노드 40"), "{}", out.err);
        let calls = fake.calls.lock().unwrap().clone();
        assert_eq!(calls.len(), 3, "{calls:?}");
        let mut out = Captured::default();
        let cmd = parse(&s(&["new", "--title", title, "--send", "--json"])).unwrap();
        execute(cmd, &fake, &mut out).unwrap();
        let v: serde_json::Value = serde_json::from_str(&out.out).unwrap();
        assert_eq!(v["node_id"], 40);
    }

    #[test]
    fn 데몬의_거절은_종료_코드_1이다() {
        let fake = Fake::new(|_| Err(Fail::Other("흐름 규칙: 완료 조건이 없습니다".into())));
        let mut out = Captured::default();
        let e = execute(parse(&s(&["move", "1", "진행"])).unwrap(), &fake, &mut out).unwrap_err();
        assert_eq!(e.code(), 1);
        assert!(e.message().contains("완료 조건이 없습니다"));
    }
}
