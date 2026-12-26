use dendra_core::law::View;
use dendra_core::proto::{Request, Response, ReviewNow};
use dendra_core::t;
use serde::Serialize;

use super::args::{self, flag};
use super::fail::unexpected;
use super::registry::{Bare, Command, Group, Section};
use super::{Ctx, Fail};

pub static GROUP: Group = Group {
    name: "role",
    section: Section::People,
    about: || t!("역할이 실제로 도는 권한"),
    commands: &[
        Command {
            verb: "",
            usage: || t!("role [--json]"),
            about: || {
                t!(
                    "모든 역할이 실제로 도는 권한. 역할 파일의 권한 칸을 Dendra가 바꾼 것이다(꼴 밖의 말은 가장 좁게 본다)."
                )
            },
            model: false,
        },
        Command {
            verb: "show",
            usage: || t!("role show <역할> [--json]"),
            about: || {
                t!("역할 하나의 실제 권한, 알아본 마디, Claude Code deny, Codex 인자와 한계.")
            },
            model: false,
        },
        Command {
            verb: "node",
            usage: || t!("role node <노드> [--json]"),
            about: || {
                t!(
                    "노드가 맡은 역할(작업하는 열린 카드의 담당 역할)로 도는 실제 권한. 역할이 없으면 회사 설정 그대로다."
                )
            },
            model: false,
        },
        Command {
            verb: "card",
            usage: || t!("role card <카드> [--json]"),
            about: || {
                t!(
                    "카드의 검토 세션마다 맡은 역할과 지금 완료 조건을 체크할 수 있는지(사람이 보낸 턴 기준)."
                )
            },
            model: false,
        },
    ],
    bare: Bare::Run,
    autostart: super::registry::Autostart::Yes,
    run,
};

fn parse(a: &[String]) -> Result<(Request, bool), Fail> {
    let p = args::parse("role", a, &[flag("--json")])?;
    let pos = &p.positional;
    let req =
        match pos.first().map(String::as_str) {
            None => Request::Roles {
                node: None,
                role: None,
                card: None,
            },
            Some("show") if pos.len() == 2 => Request::Roles {
                node: None,
                role: Some(pos[1].clone()),
                card: None,
            },
            Some("node") if pos.len() == 2 => Request::Roles {
                node: Some(pos[1].parse().map_err(|_| {
                    Fail::usage(t!("노드 번호가 숫자가 아닙니다: {s}", s = pos[1]))
                })?),
                role: None,
                card: None,
            },
            Some("card") if pos.len() == 2 => Request::Roles {
                node: None,
                role: None,
                card: Some(pos[1].parse().map_err(|_| {
                    Fail::usage(t!("카드 번호가 숫자가 아닙니다: {s}", s = pos[1]))
                })?),
            },
            Some(v @ ("show" | "node" | "card")) => {
                return Err(Fail::usage(t!(
                    "role {v}에는 인자가 하나 필요합니다",
                    v = v
                )));
            }
            Some(v) => return Err(Fail::usage(t!("알 수 없는 role 동작: {v}", v = v))),
        };
    Ok((req, p.flag("--json")))
}

#[derive(Serialize)]
struct Out {
    roles: Vec<View>,
    node: Option<View>,
    gaps: Vec<String>,
    asked_node: Option<i64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    reviews: Vec<ReviewNow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    asked_card: Option<u32>,
}

fn text(o: &Out) -> String {
    let mut s = String::new();
    if let Some(n) = o.asked_card {
        if o.reviews.is_empty() {
            return t!(
                "카드 {no}에는 검토 세션이 없습니다.",
                no = format!("{n:03}")
            );
        }
        s.push_str(&t!(
            "카드 {no}의 검토 세션(사람이 그 검토 세션에 보낸 턴 기준, 사람 없이 시작된 턴은 늘 거절)\n",
            no = format!("{n:03}")
        ));
        for r in &o.reviews {
            s.push_str(&t!(
                "- 노드 {node} · {role} · 지금 완료 조건 체크 {can}({why}){older}\n",
                node = r.node,
                role = r.role,
                can = if r.check { t!("가능") } else { t!("불가") },
                why = r.why,
                older = if r.latest {
                    ""
                } else {
                    t!(" · 같은 역할의 앞 검토 세션")
                }
            ));
        }
        return s.trim_end().to_string();
    }
    if let Some(n) = o.asked_node {
        match &o.node {
            Some(v) => s.push_str(&t!(
                "노드 {n}이(가) 실제로 도는 권한\n{text}",
                n = n,
                text = v.to_text()
            )),
            None => s.push_str(&t!("노드 {n}의 권한을 받지 못했다.\n", n = n)),
        }
        if o.roles.len() > 1 {
            s.push_str(t!("\n역할마다:\n"));
            for r in &o.roles {
                s.push_str(&r.to_text());
            }
        }
    } else if o.roles.is_empty() {
        s.push_str(t!("역할이 없습니다(roles/ 아래 역할 폴더).\n"));
    } else {
        for r in &o.roles {
            s.push_str(&r.to_text());
            s.push('\n');
        }
    }
    s.push_str(t!("\n남는 한계(Claude Code):\n"));
    for g in &o.gaps {
        s.push_str(&format!("- {g}\n"));
    }
    s.trim_end().to_string()
}

fn run(a: &[String], ctx: &mut Ctx) -> Result<(), Fail> {
    let (req, json) = parse(a)?;
    let (asked_node, asked_card) = match &req {
        Request::Roles { node, card, .. } => (*node, *card),
        _ => (None, None),
    };
    match ctx.daemon.request(&req)? {
        Response::Roles {
            roles,
            node,
            gaps,
            reviews,
        } => {
            let o = Out {
                roles,
                node: node.map(|v| *v),
                gaps,
                asked_node,
                reviews,
                asked_card,
            };
            ctx.out.show(json, &o, |o, out| out.out(&text(o)))
        }
        other => Err(unexpected(other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 인자를_읽는다() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(
            parse(&[]).unwrap().0,
            Request::Roles {
                node: None,
                role: None,
                card: None,
            }
        );
        assert_eq!(
            parse(&s(&["show", "백엔드 개발", "--json"])).unwrap(),
            (
                Request::Roles {
                    node: None,
                    role: Some("백엔드 개발".into()),
                    card: None,
                },
                true
            )
        );
        assert_eq!(
            parse(&s(&["node", "7"])).unwrap().0,
            Request::Roles {
                node: Some(7),
                role: None,
                card: None,
            }
        );
        assert_eq!(
            parse(&s(&["card", "12", "--json"])).unwrap(),
            (
                Request::Roles {
                    node: None,
                    role: None,
                    card: Some(12),
                },
                true
            )
        );
        for bad in [
            &["node", "칠"][..],
            &["show"],
            &["list"],
            &["node", "1", "2"],
            &["card"],
            &["card", "열둘"],
        ] {
            assert_eq!(parse(&s(bad)).unwrap_err().code(), 2, "{bad:?}");
        }
        assert!(!GROUP.calls_model("") && !GROUP.calls_model("node") && !GROUP.calls_model("card"));
    }
}
