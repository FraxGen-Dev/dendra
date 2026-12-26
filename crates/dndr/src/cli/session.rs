use dendra_core::adapter::TurnOptions;
use dendra_core::proto::{Request, Response, SessionInfo, TurnReport};
use dendra_core::t;

use super::args::{self, flag, many, value};
use super::client::Daemon;
use super::fail::unexpected;
use super::output::Output;
use super::registry::{Bare, Command, Group, Section};
use super::{Ctx, Fail};

pub static GROUP: Group = Group {
    name: "session",
    section: Section::Advanced,
    about: || t!("노드의 에이전트 세션"),
    commands: &[
        Command {
            verb: "send",
            usage: || {
                t!(
                    "session send <노드> [--model <모델>] [--tools <도구>] [--allowed-tools <규칙>]... [--json] [--] <메시지>"
                )
            },
            about: || {
                t!(
                    "메시지를 보내고 턴이 끝날 때까지 기다린 뒤 응답을 출력한다. 턴이 끝나면 에이전트 프로세스는\n\
                    내려간다. 기다리는 동안 이 명령을 끝내면 턴은 중단된다.\n\
                    에이전트 턴 안에서 보내면 맡기기다: 맡은 턴은 따로 돌고, 맡긴 일 번호를 바로\n\
                    출력한다. 결과는 `session wait <번호>`로 받는다.\n\
                    --tools \"\"는 도구를 모두 끈다. --allowed-tools는 여러 번 줄 수 있다."
                )
            },
            model: true,
        },
        Command {
            verb: "start",
            usage: || t!("session start <노드> --cwd <폴더>"),
            about: || {
                t!(
                    "노드에 새 세션을 붙인다. 모델은 부르지 않는다. <폴더>는 에이전트의 작업 폴더다. 어느 에이전트(Claude, Codex)가\n\
                    일할지는 첫 메시지를 보낼 때 정해진다(`dndr agent node <노드>`)."
                )
            },
            model: false,
        },
        Command {
            verb: "show",
            usage: || t!("session show <노드> [--json]"),
            about: || t!("세션, 턴, fork 지점으로 쓸 assistant 메시지 uuid를 출력한다"),
            model: false,
        },
        Command {
            verb: "fork",
            usage: || t!("session fork <노드> --title <제목> [--kind <종류>] [--at <메시지 uuid>]"),
            about: || {
                t!(
                    "세션을 fork한 자식 노드를 만들고 id를 출력한다. 모델은 부르지 않는다.\n\
                    --at이 없으면 지금 대화의 끝에서, 있으면 그 assistant 메시지에서 자른다.\n\
                    실제 fork는 자식 노드의 첫 send에서 일어난다."
                )
            },
            model: false,
        },
        Command {
            verb: "interrupt",
            usage: || t!("session interrupt <노드>"),
            about: || t!("진행 중인 턴을 멈추게 한다(에이전트에 중단 요청을 보낸다)"),
            model: false,
        },
        Command {
            verb: "stop",
            usage: || t!("session stop <노드>"),
            about: || t!("진행 중인 턴의 에이전트 프로세스를 하위 프로세스까지 모두 끝낸다"),
            model: false,
        },
        Command {
            verb: "wait",
            usage: || t!("session wait [<맡긴 일 번호>] [--timeout <초>] [--json]"),
            about: || {
                t!(
                    "맡긴 일의 결과를 기다려 출력한다. 모델은 부르지 않는다. 번호는 에이전트 턴 안의\n\
                    `session send`가 준 것이다. 번호 없이 에이전트 턴 안에서 부르면 그 노드가 받을 결과 하나를\n\
                    기다린다(기다릴 것이 없으면 바로 끝난다). --timeout은 기본 100초, 많아야 600초이고 여러 번 부를 수\n\
                    있다. 그 안에 끝나지 않으면 종료 코드 1, 맡은 턴이 오류로 끝났으면 4."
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
    Send(Request, bool),
    Start(Request),
    Show(i64, bool),
    Fork(Request),
    Interrupt(i64),
    Stop(i64),
    Wait(Request, bool),
}

fn parse(a: &[String]) -> Result<Cmd, Fail> {
    let (verb, rest) = a
        .split_first()
        .ok_or_else(|| Fail::usage(t!("session 뒤에 동작이 필요합니다")))?;
    match verb.as_str() {
        "send" => parse_send(rest),
        "start" => {
            let p = args::parse("session start", rest, &[value("--cwd")])?;
            let usage = t!("session start <노드> --cwd <폴더>");
            let node = &p.exactly(1, usage)?[0];
            let cwd = p
                .value("--cwd")
                .ok_or_else(|| Fail::usage(t!("사용법: dndr {usage}", usage = usage)))?;
            Ok(Cmd::Start(Request::SessionStart {
                node_id: args::node_id(node)?,
                cwd: args::absolute(&cwd, t!("작업 폴더"))?,
            }))
        }
        "show" => {
            let p = args::parse("session show", rest, &[flag("--json")])?;
            let node = &p.exactly(1, t!("session show <노드> [--json]"))?[0];
            Ok(Cmd::Show(args::node_id(node)?, p.flag("--json")))
        }
        "fork" => {
            let p = args::parse(
                "session fork",
                rest,
                &[value("--title"), value("--kind"), value("--at")],
            )?;
            let node = &p.exactly(1, t!("session fork <노드> --title <제목> …"))?[0];
            let title = p
                .value("--title")
                .ok_or_else(|| Fail::usage(t!("--title이 필요합니다")))?;
            Ok(Cmd::Fork(Request::SessionFork {
                node_id: args::node_id(node)?,
                title,
                kind: p.value("--kind"),
                at: p.value("--at"),
            }))
        }
        "wait" => {
            let p = args::parse("session wait", rest, &[value("--timeout"), flag("--json")])?;
            let delegation =
                match p.positional.as_slice() {
                    [] => None,
                    [n] => Some(n.trim().parse::<i64>().ok().filter(|n| *n > 0).ok_or_else(
                        || Fail::usage(t!("맡긴 일 번호는 1 이상의 정수여야 합니다: {n}", n = n)),
                    )?),
                    _ => {
                        return Err(Fail::usage(t!(
                            "사용법: dndr session wait [<맡긴 일 번호>] [--timeout <초>] [--json]"
                        )));
                    }
                };
            let timeout_secs = match p.value("--timeout") {
                Some(t) => Some(t.trim().parse::<u64>().map_err(|_| {
                    Fail::usage(t!("--timeout은 0 이상의 초여야 합니다: {t}", t = t))
                })?),
                None => None,
            };
            Ok(Cmd::Wait(
                Request::SessionWait {
                    delegation,
                    timeout_secs,
                },
                p.flag("--json"),
            ))
        }
        "interrupt" | "stop" => {
            let p = args::parse("session", rest, &[])?;
            let node = args::node_id(&p.exactly(1, t!("session interrupt|stop <노드>"))?[0])?;
            Ok(if verb == "stop" {
                Cmd::Stop(node)
            } else {
                Cmd::Interrupt(node)
            })
        }
        other => Err(Fail::usage(t!(
            "알 수 없는 session 동작: {other}",
            other = other
        ))),
    }
}

fn parse_send(rest: &[String]) -> Result<Cmd, Fail> {
    let p = args::parse(
        "session send",
        rest,
        &[
            value("--model"),
            value("--tools"),
            many("--allowed-tools"),
            flag("--json"),
        ],
    )?;
    let (node, words) = p
        .positional
        .split_first()
        .ok_or_else(|| Fail::usage(t!("사용법: dndr session send <노드> [옵션] [--] <메시지>")))?;
    let message = match p.dashdash {
        Some(1) => words.join(" "),
        Some(_) | None if words.len() > 1 => {
            return Err(Fail::usage(t!(
                "메시지는 하나여야 합니다. 공백이 있으면 따옴표로 묶으십시오."
            )));
        }
        _ => words.first().cloned().unwrap_or_default(),
    };
    if message.trim().is_empty() {
        return Err(Fail::usage(t!("보낼 메시지가 없습니다")));
    }
    Ok(Cmd::Send(
        Request::SessionSend {
            node_id: args::node_id(node)?,
            message,
            options: TurnOptions {
                model: p.value("--model"),
                tools: p.value("--tools"),
                allowed_tools: p.values("--allowed-tools"),
                ..TurnOptions::default()
            },
        },
        p.flag("--json"),
    ))
}

fn run(a: &[String], ctx: &mut Ctx) -> Result<(), Fail> {
    execute(parse(a)?, ctx.daemon, ctx.out)
}

fn execute(cmd: Cmd, daemon: &dyn Daemon, out: &mut dyn Output) -> Result<(), Fail> {
    match cmd {
        Cmd::Send(req, json) => match daemon.request(&req)? {
            Response::Turn { report } => turn(&report, json, out),
            d @ Response::Delegated { .. } => delegated(&d, json, out),
            other => Err(unexpected(other)),
        },
        Cmd::Start(req) => match daemon.request(&req)? {
            Response::Node { node } => {
                out.line(&node.native_session_id.unwrap_or_default());
                Ok(())
            }
            other => Err(unexpected(other)),
        },
        Cmd::Show(node_id, json) => match daemon.request(&Request::SessionShow { node_id })? {
            Response::Session { info } => out.show(json, &*info, session_text),
            other => Err(unexpected(other)),
        },
        Cmd::Fork(req) => match daemon.request(&req)? {
            Response::Node { node } => {
                out.line(&node.id.to_string());
                Ok(())
            }
            other => Err(unexpected(other)),
        },
        Cmd::Interrupt(node_id) => match daemon.request(&Request::SessionInterrupt { node_id })? {
            Response::Ok => {
                out.line(t!("중단 요청을 보냈습니다. 결과는 send 쪽에 나옵니다."));
                Ok(())
            }
            other => Err(unexpected(other)),
        },
        Cmd::Stop(node_id) => match daemon.request(&Request::SessionStop { node_id })? {
            Response::Ok => {
                out.line(t!("에이전트 프로세스를 끝냈습니다."));
                Ok(())
            }
            other => Err(unexpected(other)),
        },
        Cmd::Wait(req, json) => match daemon.request(&req)? {
            w @ Response::Waited { .. } => waited(&w, json, out),
            other => Err(unexpected(other)),
        },
    }
}

fn delegated(d: &Response, json: bool, out: &mut dyn Output) -> Result<(), Fail> {
    let Response::Delegated {
        delegation,
        notices,
    } = d
    else {
        return Err(unexpected(d.clone()));
    };
    if json {
        return out.json(d);
    }
    for n in notices {
        out.note(&t!("dndr: 알림: {n}", n = n));
    }
    out.line(&t!(
        "맡긴 일 {id}번: 노드 {to}에 맡겼습니다. 결과는 `dndr session wait {id}`로 받습니다.",
        id = delegation.id,
        to = delegation.to_node
    ));
    Ok(())
}

const WAIT_TEXT_MAX: usize = 4000;

const WAIT_DENIED_NAMES: usize = 5;
const WAIT_DENIED_CHARS: usize = 40;

fn denied_names(denied: &[String]) -> String {
    let mut names: Vec<String> = denied
        .iter()
        .take(WAIT_DENIED_NAMES)
        .map(|n| {
            n.chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .take(WAIT_DENIED_CHARS)
                .collect()
        })
        .collect();
    if denied.len() > WAIT_DENIED_NAMES {
        names.push(t!("외 {n}개", n = denied.len() - WAIT_DENIED_NAMES));
    }
    names.join(", ")
}

fn waited(w: &Response, json: bool, out: &mut dyn Output) -> Result<(), Fail> {
    let Response::Waited {
        running,
        delegation,
        entry,
        outstanding,
    } = w
    else {
        return Err(unexpected(w.clone()));
    };
    if json {
        out.json(w)?;
    }
    if *running {
        let ids = outstanding
            .iter()
            .map(|i| t!("{i}번", i = i))
            .collect::<Vec<_>>()
            .join(", ");
        let again = match (outstanding.as_slice(), delegation) {
            ([_, _, ..], _) => "dndr session wait".to_string(),
            (_, Some(d)) => format!("dndr session wait {}", d.id),
            ([one], None) => format!("dndr session wait {one}"),
            ([], None) => "dndr session wait".to_string(),
        };
        return Err(Fail::Other(t!(
            "아직 도는 맡긴 일 {n}개({ids})가 끝나지 않았습니다(기다리는 시간이 지났습니다). 다시 기다리려면 `{again}`를 \
             하십시오.",
            n = outstanding.len().max(1),
            ids = ids,
            again = again
        )));
    }
    let Some(d) = delegation else {
        if !json {
            out.line(t!(
                "기다릴 맡긴 일이 없습니다(이 노드가 받을 결과가 모두 닿았고 도는 것도 없습니다)."
            ));
        }
        return Ok(());
    };
    if !json {
        let what = match d.state.as_str() {
            "blocked" => t!(
                "막힘. 허락이 필요한 도구 호출을 묻지 않고 거절했습니다({names})",
                names = denied_names(&d.denied)
            ),
            "stopped" => t!(
                "중단됨({outcome})",
                outcome = d.outcome.as_deref().unwrap_or("?")
            ),
            "error" => t!(
                "오류로 끝남({outcome})",
                outcome = d.outcome.as_deref().unwrap_or("?")
            ),
            _ => t!("끝남").into(),
        };
        let ledger = d
            .ledger_id
            .map(|l| t!(", 대장 {l}번", l = l))
            .unwrap_or_default();
        out.line(&t!(
            "맡긴 일 {id}번(노드 {from} → 노드 {to}{ledger}): {what}",
            id = d.id,
            from = d.from_node,
            to = d.to_node,
            ledger = ledger,
            what = what
        ));
        let up = d.up_note.as_deref().filter(|u| !u.trim().is_empty());
        if let Some(up) = up {
            out.line(t!(
                "맡은 턴이 끝날 때 Dendra가 덧붙인 것(맡은 에이전트가 쓴 글이 아님):"
            ));
            for l in dendra_core::store::delegation_up_lines(up, d.ledger_id) {
                out.line(&format!("    {l}"));
            }
        }
        let reply = entry.as_ref().map(|e| {
            let t = e.result_text.as_str();
            match up.and_then(|u| t.strip_suffix(u)) {
                Some(rest) => rest.trim_end(),
                None => t,
            }
        });
        if let Some(e) = entry
            && let Some(reply) = reply.filter(|r| !r.is_empty())
        {
            out.line(t!("맡은 에이전트의 응답:"));
            let total = reply.chars().count();
            if total > WAIT_TEXT_MAX {
                let head: String = reply.chars().take(WAIT_TEXT_MAX).collect();
                out.line(&head);
                out.line(&t!(
                    "(응답이 길어 뒤 {n}자를 줄였습니다. 전체는 `dndr log show {id}`로 봅니다.)",
                    n = total - WAIT_TEXT_MAX,
                    id = e.id
                ));
            } else {
                out.line(reply);
            }
        }
    }
    if d.is_error || d.state == "stopped" {
        return Err(Fail::Turn(t!(
            "맡은 턴이 정상적으로 끝나지 않았습니다: {outcome} (맡긴 일 {id}번)",
            outcome = d.outcome.as_deref().unwrap_or("?"),
            id = d.id
        )));
    }
    Ok(())
}

pub(super) fn turn(r: &TurnReport, json: bool, out: &mut dyn Output) -> Result<(), Fail> {
    for n in &r.notices {
        out.note(&t!("dndr: 알림: {n}", n = n));
    }
    if json {
        out.json(r)?;
    } else if !r.text.is_empty() {
        out.line(&r.text);
    }
    if r.is_error {
        return Err(Fail::Turn(t!(
            "턴이 정상적으로 끝나지 않았습니다: {outcome} (노드 {node}, 턴 {turn})",
            outcome = r.outcome,
            node = r.node_id,
            turn = r.turn_id
        )));
    }
    Ok(())
}

fn session_text(info: &SessionInfo, out: &mut dyn Output) {
    let n = &info.node;
    out.line(&t!(
        "노드 {id} {kind} {title}",
        id = n.id,
        kind = n.kind,
        title = n.title
    ));
    let Some(sid) = &n.native_session_id else {
        out.line(t!("세션 없음"));
        return;
    };
    out.line(&t!(
        "에이전트 {provider}, 세션 {sid}",
        provider = n.provider.as_deref().unwrap_or("?"),
        sid = sid
    ));
    if let Some(cwd) = &n.cwd {
        out.line(&t!("작업 폴더 {cwd}", cwd = cwd));
    }
    if let (Some(p), Some(fp)) = (n.parent_id, &n.fork_point) {
        out.line(&t!("fork 지점: 노드 {p}의 {fp}", p = p, fp = fp));
    }
    match info.running_pid {
        Some(pid) => out.line(&t!("상태: 턴 진행 중 (pid {pid})", pid = pid)),
        None => out.line(t!("상태: 쉬는 중 (프로세스 없음)")),
    }
    for t in &info.turns {
        let cost = match t.cost_usd {
            Some(c) => format!(" ${c:.4}"),
            None if t.outcome.is_some() && n.provider.as_deref() == Some("codex") => {
                t!(" 비용 알 수 없음").into()
            }
            None => String::new(),
        };
        out.line(&t!(
            "턴 {id} {at} {outcome}{cost}",
            id = t.id,
            at = dendra_core::clock::local_short(&t.started_at),
            outcome = t.outcome.as_deref().unwrap_or(t!("진행 중")),
            cost = cost
        ));
        for m in info.messages.iter().filter(|m| m.turn_id == t.id) {
            out.line(&format!("  {} {}", m.uuid, m.preview));
        }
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

    fn message(v: &[&str]) -> Result<String, Fail> {
        match parse(&s(v))? {
            Cmd::Send(Request::SessionSend { message, .. }, _) => Ok(message),
            c => panic!("{c:?}"),
        }
    }

    #[test]
    fn 보내기의_메시지는_하나이고_대시대시_뒤는_모두_메시지다() {
        assert_eq!(
            message(&["send", "3", "안녕 하세요"]).unwrap(),
            "안녕 하세요"
        );
        assert_eq!(
            message(&[
                "send",
                "3",
                "--model",
                "haiku",
                "--",
                "--help",
                "는",
                "메시지"
            ])
            .unwrap(),
            "--help 는 메시지"
        );
        assert_eq!(message(&["send", "3", "하나", "둘"]).unwrap_err().code(), 2);
        assert_eq!(
            message(&["send", "3", "하나", "--", "둘"])
                .unwrap_err()
                .code(),
            2
        );
        assert_eq!(message(&["send", "3", "  "]).unwrap_err().code(), 2);
        assert_eq!(message(&["send", "삼", "x"]).unwrap_err().code(), 2);
        let Cmd::Send(Request::SessionSend { options, .. }, true) = parse(&s(&[
            "send",
            "3",
            "--tools",
            "",
            "--allowed-tools",
            "Read",
            "--allowed-tools",
            "Bash(git:*)",
            "--json",
            "x",
        ]))
        .unwrap() else {
            panic!()
        };
        assert_eq!(options.tools.as_deref(), Some(""));
        assert_eq!(options.allowed_tools, ["Read", "Bash(git:*)"]);
    }

    #[test]
    fn 오류로_끝난_턴은_종료_코드_4다() {
        let fake = Fake::new(|req| match req {
            Request::SessionSend { node_id: 3, .. } => Ok(Response::Turn {
                report: Box::new(TurnReport {
                    node_id: 3,
                    turn_id: 9,
                    outcome: "aborted".into(),
                    is_error: true,
                    text: "멈춘 답".into(),
                    ..crate::cli::tests::turn_report()
                }),
            }),
            r => panic!("{r:?}"),
        });
        let mut out = Captured::default();
        let e = execute(parse(&s(&["send", "3", "하나"])).unwrap(), &fake, &mut out).unwrap_err();
        assert_eq!(e.code(), 4);
        assert_eq!(out.out, "멈춘 답\n");
    }
}
