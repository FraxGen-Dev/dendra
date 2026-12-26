use dendra_core::agent::Side;
use dendra_core::proto::agents::{AgentsOp, AgentsView, Now};
use dendra_core::proto::{Request, Response};
use dendra_core::t;

use super::args::{self, flag, value};
use super::fail::unexpected;
use super::registry::{Bare, Command, Group, Section};
use super::{Ctx, Fail};

pub static GROUP: Group = Group {
    name: "agent",
    section: Section::People,
    about: || t!("일하는 에이전트(Claude, Codex)"),
    commands: &[
        Command {
            verb: "",
            usage: || t!("agent [--json]"),
            about: || t!("쓸 수 있는 에이전트와 회사 설정."),
            model: false,
        },
        Command {
            verb: "card",
            usage: || t!("agent card <카드> [--json]"),
            about: || t!("카드의 일을 어느 에이전트가 왜 하는지."),
            model: false,
        },
        Command {
            verb: "node",
            usage: || t!("agent node <노드> [--json]"),
            about: || t!("노드의 대화를 어느 에이전트가 왜 하는지(검토 대화 등)."),
            model: false,
        },
        Command {
            verb: "use",
            usage: || t!("agent use <카드> <claude|codex|auto> [--json]"),
            about: || {
                t!(
                    "카드의 일을 맡을 에이전트를 바꾼다. auto는 Dendra가 정하게 되돌린다. 이미 일한 카드면 그 에이전트의 새\n\
                    대화를 연다(파일과 카드 기록은 이어지고 나눈 대화는 넘어가지 않는다)."
                )
            },
            model: false,
        },
        Command {
            verb: "company",
            usage: || t!("agent company [--default <claude|codex>] [--review <on|off>] [--json]"),
            about: || {
                t!("회사 기본값과, 검토를 일한 쪽이 아닌 에이전트가 할지. 승인하는 사람만 바꾼다.")
            },
            model: false,
        },
    ],
    bare: Bare::Run,
    autostart: super::registry::Autostart::Yes,
    run,
};

#[derive(Debug, PartialEq, Eq)]
enum Cmd {
    Show(AgentsOp),
    Use(u32, Option<Side>),
    Company(Option<Side>, Option<bool>),
}

fn side(s: &str) -> Result<Side, Fail> {
    Side::parse(s).ok_or_else(|| Fail::usage(t!("에이전트는 claude나 codex입니다: {s}", s = s)))
}

fn parse(a: &[String]) -> Result<(Cmd, bool), Fail> {
    let p = args::parse(
        "agent",
        a,
        &[flag("--json"), value("--default"), value("--review")],
    )?;
    let (default, review) = (p.value("--default"), p.value("--review"));
    let pos: Vec<&str> = p.positional.iter().map(String::as_str).collect();
    if pos.first() != Some(&"company") && (default.is_some() || review.is_some()) {
        return Err(Fail::usage(t!(
            "--default와 --review는 agent company에만 씁니다"
        )));
    }
    let show = |node, card| Cmd::Show(AgentsOp::Show { node, card });
    let cmd = match pos[..] {
        [] => show(None, None),
        ["card", n] => show(None, Some(args::card_number(n)?)),
        ["node", n] => show(Some(args::node_id(n)?), None),
        ["use", n, who] => Cmd::Use(
            args::card_number(n)?,
            match who {
                "auto" => None,
                _ => Some(side(who)?),
            },
        ),
        ["company"] => Cmd::Company(
            default.as_deref().map(side).transpose()?,
            match review.as_deref() {
                None => None,
                Some("on") => Some(true),
                Some("off") => Some(false),
                Some(v) => {
                    return Err(Fail::usage(t!("--review는 on이나 off입니다: {v}", v = v)));
                }
            },
        ),
        _ => {
            return Err(Fail::usage(t!(
                "사용법: dndr {usage}",
                usage =
                    t!("agent [card <카드>|node <노드>|use <카드> <claude|codex|auto>|company]")
            )));
        }
    };
    Ok((cmd, p.flag("--json")))
}

fn now_text(n: &Now) -> String {
    if let Some(why) = &n.refused {
        return t!("맡을 수 있는 에이전트가 없습니다: {why}", why = why);
    }
    let Some(side) = n.side else {
        return t!("에이전트가 하나뿐이라 고르지 않습니다.").into();
    };
    let mut s = format!("{}: {}", side.shown(), n.why.as_deref().unwrap_or("-"));
    if let Some(id) = n.node {
        s.push_str(&t!(" (노드 {n})", n = id));
    }
    s
}

fn text(v: &AgentsView) -> String {
    if v.agents.is_empty() {
        return t!("에이전트가 하나뿐이라 고르지 않습니다.").into();
    }
    if let Some(n) = &v.now {
        return now_text(n);
    }
    let mut lines: Vec<String> = v
        .agents
        .iter()
        .map(|a| {
            let state = a.text.as_deref().unwrap_or(t!("쓸 수 있습니다"));
            format!("{}: {state}", a.side.shown())
        })
        .collect();
    lines.push(t!(
        "회사 기본값: {agent}",
        agent = v.company.default.unwrap_or(Side::Claude).shown()
    ));
    lines.push(
        if v.company.other_reviews {
            t!("검토: 일한 쪽이 아닌 에이전트가 합니다")
        } else {
            t!("검토: 일과 같은 차례로 정합니다")
        }
        .into(),
    );
    lines.join("\n")
}

fn run(a: &[String], ctx: &mut Ctx) -> Result<(), Fail> {
    let (cmd, json) = parse(a)?;
    let ask = |op: AgentsOp| match ctx.daemon.request(&Request::Agents { op })? {
        Response::Agents { view } => Ok(*view),
        other => Err(unexpected(other)),
    };
    let view = match cmd {
        Cmd::Show(op) => ask(op)?,
        Cmd::Use(card, side) => {
            let now = ask(AgentsOp::Show {
                node: None,
                card: Some(card),
            })?
            .now;
            match side {
                Some(side) if now.is_some_and(|n| n.started) => {
                    ask(AgentsOp::Fresh { card, side })?
                }
                side => ask(AgentsOp::Pick {
                    node: None,
                    card: Some(card),
                    side,
                })?,
            }
        }
        Cmd::Company(default, review) => {
            let seen = ask(AgentsOp::Show {
                node: None,
                card: None,
            })?;
            if default.is_none() && review.is_none() {
                seen
            } else {
                ask(AgentsOp::Company {
                    default: default.or(seen.company.default),
                    other_reviews: review.unwrap_or(seen.company.other_reviews),
                })?
            }
        }
    };
    ctx.out
        .show(json, &view, |v, o| o.out(&format!("{}\n", text(v))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use dendra_core::agent::Company;
    use dendra_core::proto::agents::State;

    fn p(v: &[&str]) -> Result<Cmd, Fail> {
        parse(&v.iter().map(|x| x.to_string()).collect::<Vec<_>>()).map(|(c, _)| c)
    }

    #[test]
    fn 인자를_읽는다() {
        let show = |node, card| Cmd::Show(AgentsOp::Show { node, card });
        assert_eq!(p(&[]).unwrap(), show(None, None));
        assert_eq!(p(&["card", "12"]).unwrap(), show(None, Some(12)));
        assert_eq!(p(&["node", "7"]).unwrap(), show(Some(7), None));
        assert_eq!(
            p(&["use", "12", "codex"]).unwrap(),
            Cmd::Use(12, Some(Side::Codex))
        );
        assert_eq!(p(&["use", "12", "auto"]).unwrap(), Cmd::Use(12, None));
        assert_eq!(p(&["company"]).unwrap(), Cmd::Company(None, None));
        assert_eq!(
            p(&["company", "--default", "codex", "--review", "off"]).unwrap(),
            Cmd::Company(Some(Side::Codex), Some(false))
        );
        for bad in [
            &["use", "12"][..],
            &["use", "12", "gemini"],
            &["card"],
            &["card", "열둘"],
            &["company", "--review", "maybe"],
            &["card", "12", "--default", "codex"],
            &["list"],
        ] {
            assert_eq!(p(bad).unwrap_err().code(), 2, "{bad:?}");
        }
    }

    #[test]
    fn 쪽과_까닭과_회사_설정을_보인다() {
        let mut v = AgentsView {
            both: true,
            agents: Side::ALL
                .map(|side| State {
                    side,
                    absent: None,
                    text: None,
                })
                .into(),
            company: Company {
                default: Some(Side::Codex),
                other_reviews: true,
            },
            can_set: true,
            staff: false,
            now: None,
        };
        let s = text(&v);
        assert!(s.contains("Claude") && s.contains(&t!("회사 기본값: {agent}", agent = "Codex")));
        v.now = Some(Now {
            node: Some(7),
            side: Some(Side::Codex),
            why: Some("까닭".into()),
            ..Now::default()
        });
        assert!(text(&v).starts_with("Codex: 까닭") && text(&v).contains('7'));
        assert_eq!(
            text(&AgentsView::default()),
            t!("에이전트가 하나뿐이라 고르지 않습니다.")
        );
    }
}
