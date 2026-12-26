use dendra_core::t;
use std::collections::BTreeMap;

use dendra_core::proto::{Request, Response};
use dendra_core::store::{KINDS, NewNode, Node};

use super::args::{self, flag, value};
use super::fail::unexpected;
use super::output::Output;
use super::registry::{Bare, Command, Group, Section};
use super::{Ctx, Fail};

pub static GROUP: Group = Group {
    name: "node",
    section: Section::Advanced,
    about: || t!("노드 트리"),
    commands: &[
        Command {
            verb: "add",
            usage: || t!("node add --kind <종류> --title <제목> [--parent <id>]"),
            about: || {
                t!("노드를 추가하고 id를 출력한다. 종류: company, service, feature, card, request")
            },
            model: false,
        },
        Command {
            verb: "list",
            usage: || t!("node list [--json]"),
            about: || t!("노드 트리를 출력한다"),
            model: false,
        },
    ],
    bare: Bare::Help,
    autostart: super::registry::Autostart::Yes,
    run,
};

#[derive(Debug)]
enum Cmd {
    Add(NewNode),
    List(bool),
}

fn parse(a: &[String]) -> Result<Cmd, Fail> {
    let (verb, rest) = a
        .split_first()
        .ok_or_else(|| Fail::usage(t!("node 뒤에 동작이 필요합니다")))?;
    match verb.as_str() {
        "add" => {
            let p = args::parse(
                "node add",
                rest,
                &[value("--kind"), value("--title"), value("--parent")],
            )?;
            p.exactly(
                0,
                t!("node add --kind <종류> --title <제목> [--parent <id>]"),
            )?;
            let parent_id = match p.value("--parent") {
                Some(v) => Some(
                    v.parse::<i64>()
                        .map_err(|_| Fail::usage(t!("--parent는 숫자여야 합니다: {v}", v = v)))?,
                ),
                None => None,
            };
            let kind = p.value("--kind").ok_or_else(|| {
                Fail::usage(t!(
                    "--kind가 필요합니다 ({kinds})",
                    kinds = KINDS.join(", ")
                ))
            })?;
            let title = p
                .value("--title")
                .ok_or_else(|| Fail::usage(t!("--title이 필요합니다")))?;
            Ok(Cmd::Add(NewNode {
                parent_id,
                kind,
                title,
            }))
        }
        "list" => {
            let p = args::parse("node list", rest, &[flag("--json")])?;
            p.exactly(0, t!("node list [--json]"))?;
            Ok(Cmd::List(p.flag("--json")))
        }
        other => Err(Fail::usage(t!(
            "알 수 없는 node 동작: {other}",
            other = other
        ))),
    }
}

fn run(a: &[String], ctx: &mut Ctx) -> Result<(), Fail> {
    match parse(a)? {
        Cmd::Add(new) => match ctx.daemon.request(&Request::NodeAdd(new))? {
            Response::Node { node } => {
                ctx.out.line(&node.id.to_string());
                Ok(())
            }
            other => Err(unexpected(other)),
        },
        Cmd::List(json) => match ctx.daemon.request(&Request::NodeList)? {
            Response::Nodes { nodes } => ctx.out.show(json, nodes.as_slice(), tree),
            other => Err(unexpected(other)),
        },
    }
}

fn tree(nodes: &[Node], out: &mut dyn Output) {
    let ids: std::collections::HashSet<i64> = nodes.iter().map(|n| n.id).collect();
    let mut children: BTreeMap<Option<i64>, Vec<&Node>> = BTreeMap::new();
    for n in nodes {
        let p = n.parent_id.filter(|p| ids.contains(p));
        children.entry(p).or_default().push(n);
    }
    fn walk(
        children: &BTreeMap<Option<i64>, Vec<&Node>>,
        at: Option<i64>,
        depth: usize,
        out: &mut dyn Output,
    ) {
        for n in children.get(&at).into_iter().flatten() {
            out.line(&format!(
                "{}{} {} {}",
                "  ".repeat(depth),
                n.id,
                n.kind,
                n.title
            ));
            walk(children, Some(n.id), depth + 1, out);
        }
    }
    walk(&children, None, 0, out);
}
