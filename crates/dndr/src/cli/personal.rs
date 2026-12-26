use dendra_core::personal::store::Status;
use dendra_core::personal::{self, Move, Op, Row, View, Where};
use dendra_core::proto::{Request, Response};
use dendra_core::t;

use super::args::{self, flag, value};
use super::fail::unexpected;
use super::output::Output;
use super::registry::{Bare, Command, Group, Section};
use super::{Ctx, Fail};

pub static GROUP: Group = Group {
    name: "personal",
    section: Section::Start,
    about: || t!("개인 설정 관리(전역 설정에서 고른 항목만 Dendra로 옮기기, 규칙 빼기)"),
    commands: &[
        Command {
            verb: "",
            usage: || t!("personal [--json]"),
            about: || {
                t!(
                    "전역 파일(~/.claude/CLAUDE.md, skill, 훅, MCP, 권한, ~/.codex/AGENTS.md)을 항목으로 쪼갠 목록,\n\
                    Dendra로 옮긴 항목, 회사 규칙을 보인다. Dendra 세션은 전역 설정을 싣지 않고, 옮긴 항목만 싣는다.\n\
                    비밀처럼 보이는 값은 가린다. 로그인 정보 파일은 열지 않는다."
                )
            },
            model: false,
        },
        Command {
            verb: "show",
            usage: || t!("personal show <키> [--json]"),
            about: || t!("항목 하나의 내용을 본다(가린 글)."),
            model: false,
        },
        Command {
            verb: "copy",
            usage: || t!("personal copy <키>..."),
            about: || {
                t!(
                    "항목을 Dendra로 옮긴다(복사). 규칙과 skill은 바로 실리고, 훅과 MCP는 회사 승인 대기로 간다.\n\
                    권한은 옮기지 않는다. 옮긴 뒤에는 전역 파일을 따라가지 않는다. 원본이 바뀌면 목록에 표시되고,\n\
                    다시 copy하면 새 원본으로 바꾼다."
                )
            },
            model: false,
        },
        Command {
            verb: "off",
            usage: || t!("personal off <키>..."),
            about: || {
                t!(
                    "옮긴 항목이나 필수가 아닌 회사 규칙을 이 사람의 Dendra 세션에서 뺀다. 필수 규칙은 뺄 수 없다."
                )
            },
            model: false,
        },
        Command {
            verb: "on",
            usage: || t!("personal on <키>..."),
            about: || t!("뺀 것을 되살린다."),
            model: false,
        },
        Command {
            verb: "approve",
            usage: || t!("personal approve <번호>... --by <이름>"),
            about: || {
                t!("승인 대기의 훅과 MCP를 수락한다. 승인자는 company/rules/approvals.md를 따른다.")
            },
            model: false,
        },
        Command {
            verb: "reject",
            usage: || t!("personal reject <번호>... --by <이름>"),
            about: || t!("승인 대기를 거절한다."),
            model: false,
        },
    ],
    bare: Bare::Run,
    autostart: super::registry::Autostart::Yes,
    run,
};

#[derive(Debug, PartialEq, Eq)]
struct Parsed {
    op: Op,
    json: bool,
}

fn nos(v: &[String]) -> Result<Vec<u32>, Fail> {
    v.iter()
        .map(|s| {
            s.parse::<u32>()
                .map_err(|_| Fail::usage(t!("승인 대기 번호가 아닙니다: {s}", s = s)))
        })
        .collect()
}

fn parse(a: &[String]) -> Result<Parsed, Fail> {
    let (verb, rest) = match a.split_first() {
        Some((v, r)) if !v.starts_with('-') => (v.as_str(), r),
        _ => ("", a),
    };
    let opts: &[args::Opt] = match verb {
        "" | "show" => &[flag("--json")],
        "approve" | "reject" => &[value("--by")],
        "copy" | "off" | "on" => &[],
        other => {
            return Err(Fail::usage(t!(
                "알 수 없는 personal 동작: {other}",
                other = other
            )));
        }
    };
    let p = args::parse("personal", rest, opts)?;
    let json = p.flag("--json");
    let need = |what: &str| -> Result<Vec<String>, Fail> {
        if p.positional.is_empty() {
            Err(Fail::usage(t!(
                "personal {verb} 뒤에 {what}이(가) 필요합니다",
                verb = verb,
                what = what
            )))
        } else {
            Ok(p.positional.clone())
        }
    };
    let op = match verb {
        "" => {
            if !p.positional.is_empty() {
                return Err(Fail::usage(t!(
                    "personal의 알 수 없는 인자: {a}",
                    a = p.positional.join(" ")
                )));
            }
            Op::List
        }
        "show" => Op::Show {
            key: p.exactly(1, t!("personal show <키>"))?[0].clone(),
        },
        "copy" => Op::Copy {
            keys: need(t!("키"))?,
        },
        "off" => Op::Off {
            keys: need(t!("키"))?,
        },
        "on" => Op::On {
            keys: need(t!("키"))?,
        },
        "approve" | "reject" => {
            let nos = nos(&need(t!("번호"))?)?;
            let by = p.value("--by").ok_or_else(|| {
                Fail::usage(t!(
                    "personal {verb}에는 --by <이름>이 필요합니다",
                    verb = verb
                ))
            })?;
            if verb == "approve" {
                Op::Approve { nos, by }
            } else {
                Op::Reject { nos, by }
            }
        }
        _ => unreachable!(),
    };
    Ok(Parsed { op, json })
}

fn run(a: &[String], ctx: &mut Ctx) -> Result<(), Fail> {
    let p = parse(a)?;
    match ctx.daemon.request(&Request::Personal { op: p.op })? {
        Response::Personal { view } => ctx.out.show(p.json, &*view, text),
        other => Err(unexpected(other)),
    }
}

fn marks(r: &Row) -> Vec<String> {
    let mut m = Vec::new();
    match r.place {
        Where::Global => {
            if r.always {
                m.push(personal::CODEX_ALWAYS.to_string());
            }
            if r.copied {
                m.push(t!("옮김").to_string());
            }
            if r.changed {
                m.push(t!("옮긴 뒤 원본이 바뀜").into());
            }
            if !r.copied {
                match r.movable {
                    Move::Approval => m.push(t!("옮기면 승인 대기").into()),
                    Move::Never => m.push(t!("옮길 수 없음").into()),
                    Move::Now => {}
                }
            }
        }
        Where::Dendra => {
            match r.status {
                Some(Status::Pending) => m.push(t!("승인 대기 {no}번", no = r.no.unwrap_or(0))),
                Some(Status::Rejected) => m.push(t!("거절됨").into()),
                _ => {}
            }
            if r.changed {
                m.push(t!("전역 원본이 바뀜(다시 copy하면 바꾼다)").into());
            }
            if r.gone {
                m.push(t!("전역 원본 없음").into());
            }
        }
        Where::Company => {
            if r.required {
                m.push(t!("필수(뺄 수 없음)").into());
            }
        }
    }
    if r.off {
        m.push(t!("뺌").into());
    }
    if r.masked {
        m.push(t!("비밀 가림").into());
    }
    if r.place == Where::Global && !r.copied {
        m.extend(r.warn.iter().cloned());
    }
    m
}

fn row_line(r: &Row) -> String {
    let m = marks(r);
    let tail = if m.is_empty() {
        String::new()
    } else {
        format!("  ({})", m.join(", "))
    };
    format!(
        "  {}  [{}] {} - {}{tail}",
        r.key,
        r.kind.label(),
        r.title,
        r.source
    )
}

fn text(v: &View, out: &mut dyn Output) {
    for d in &v.done {
        out.line(d);
    }
    if let Some(d) = &v.detail {
        out.line(&format!("{}  {} - {}", d.key, d.title, d.source));
        out.line("");
        out.line(d.text.trim_end());
        return;
    }
    if !v.done.is_empty() {
        out.line("");
    }
    let sections = [
        (
            Where::Dendra,
            t!("Dendra로 옮긴 항목(세션에 실린다. 뺀 것과 승인 대기는 빼고)"),
        ),
        (
            Where::Company,
            t!("회사 규칙(세션에 실린다. 개인 항목은 이 뒤에 붙고, 부딪히면 회사 규칙이 앞선다)"),
        ),
        (
            Where::Global,
            t!("전역 설정(Dendra 세션에 실리지 않는다. copy로 옮긴다)"),
        ),
    ];
    for (w, title) in sections {
        let rows: Vec<&Row> = v.rows.iter().filter(|r| r.place == w).collect();
        out.line(&t!("{title}: {n}개", title = title, n = rows.len()));
        for r in rows {
            out.line(&row_line(r));
        }
        out.line("");
    }
    for n in &v.notes {
        out.note(&t!("알림: {n}", n = n));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn 동작마다_요청을_만든다() {
        assert_eq!(parse(&[]).unwrap().op, Op::List);
        assert!(parse(&s(&["--json"])).unwrap().json);
        assert_eq!(
            parse(&s(&["copy", "g1a2b3", "claude:rule:CLAUDE.md#말투 규칙"]))
                .unwrap()
                .op,
            Op::Copy {
                keys: s(&["g1a2b3", "claude:rule:CLAUDE.md#말투 규칙"])
            }
        );
        assert_eq!(
            parse(&s(&["approve", "1", "2", "--by", "대표 김"]))
                .unwrap()
                .op,
            Op::Approve {
                nos: vec![1, 2],
                by: "대표 김".into()
            }
        );
        assert_eq!(parse(&s(&["approve", "1"])).unwrap_err().code(), 2);
        assert_eq!(
            parse(&s(&["approve", "하나", "--by", "a"]))
                .unwrap_err()
                .code(),
            2
        );
        assert_eq!(parse(&s(&["off"])).unwrap_err().code(), 2);
        assert_eq!(parse(&s(&["move", "x"])).unwrap_err().code(), 2);
        assert!(!GROUP.commands.iter().any(|c| c.model));
    }
}
