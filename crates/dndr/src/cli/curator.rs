use dendra_core::clock::local_short;
use dendra_core::proto::curator::{CuratorOp, View};
use dendra_core::proto::{Request, Response};
use dendra_core::t;

use super::args::{self, flag, value};
use super::fail::unexpected;
use super::output::Output;
use super::registry::{Bare, Command, Group, Section};
use super::{Ctx, Fail};

pub static GROUP: Group = Group {
    name: "curator",
    section: Section::People,
    about: || t!("큐레이터(회사 지식 돌보기)"),
    commands: &[
        Command {
            verb: "",
            usage: || t!("curator [--json]"),
            about: || {
                t!(
                    "제안, 한 일, 확인 기다림, 묻지 않고 할 것, 예상 비용을 본다. 모델을 부르지 않는다."
                )
            },
            model: false,
        },
        Command {
            verb: "run",
            usage: || t!("curator run [--by <이름>]"),
            about: || t!("지금 정리한다(사람이 시작). 예상 비용을 먼저 보려면 인자 없이 본다."),
            model: true,
        },
        Command {
            verb: "allow",
            usage: || t!("curator allow <무엇> [--by <이름>]"),
            about: || {
                t!(
                    "\"묻지 않고 할 것\"에 한 줄을 더하자고 확인 기다림에 올린다(사람이 한 번 눌러야 적힌다)."
                )
            },
            model: false,
        },
        Command {
            verb: "rule",
            usage: || {
                t!(
                    "curator rule <규칙 한 줄> [--replaces <옛 줄>] [--file <회사 규칙 파일>] [--for all|role] [--why <까닭>] [--by <이름>]"
                )
            },
            about: || {
                t!(
                    "회사 규칙 파일 끝에 한 줄을 더하자고 확인 기다림에 올린다(사람이 한 번 눌러야 들어간다).\n\
                    파일은 company/ 아래 규칙 파일이고 없으면 company/style/README.md다. 옛 규칙 줄을 바꾸는 것이면\n\
                    --replaces로 그 줄을 그대로 댄다(사람이 \"바꾸기\"를 눌러야 바뀐다). 에이전트 턴 안에서는\n\
                    사람이 그 대화에 직접 보낸 턴에서만 받고, 근거는 Dendra가 그 대화의 사람 요청에서 읽는다."
                )
            },
            model: false,
        },
        Command {
            verb: "fact",
            usage: || {
                t!(
                    "curator fact [<이름> <값> ...] [--tried <이름> <결과> ...] [--company|--team] [--by <이름>]"
                )
            },
            about: || {
                t!(
                    "회사 수첩(company/facts.md)에 적자고 올린다(사람이 \"기억하기\"를 눌러야 적힌다). 쌍을 여러 개 이어\n\
                    한 번에 올린다. 에이전트 턴 안에서는 사람이 그 대화에 직접 보낸 턴에서만 받고, 값의 숫자와 주소는\n\
                    사람이 쓴 말에 있어야 한다. 역할의 대화에서도 회사의 것으로 올린다. 그 역할만의 값이면\n\
                    --team을 붙인다."
                )
            },
            model: false,
        },
        Command {
            verb: "approve",
            usage: || t!("curator approve <번호> [--word <수락>] [--by <이름>]"),
            about: || t!("큐레이터의 제안을 수락해 반영한다"),
            model: false,
        },
        Command {
            verb: "reject",
            usage: || t!("curator reject <번호> [--by <이름>]"),
            about: || t!("큐레이터의 제안을 거절한다"),
            model: false,
        },
        Command {
            verb: "undo",
            usage: || t!("curator undo <번호> [--by <이름>]"),
            about: || t!("큐레이터가 한 일이나 수락한 제안을 되돌린다"),
            model: false,
        },
        Command {
            verb: "confirm",
            usage: || {
                t!("curator confirm <번호> [--replaces <옛 줄>] [--word <수락>] [--by <이름>]")
            },
            about: || t!("확인 기다림을 적는다(묻지 않고 할 것에 한 줄)"),
            model: false,
        },
        Command {
            verb: "refuse",
            usage: || t!("curator refuse <번호> [--by <이름>]"),
            about: || t!("확인 기다림을 적지 않는다"),
            model: false,
        },
        Command {
            verb: "revoke",
            usage: || t!("curator revoke <줄> <글> [--by <이름>]"),
            about: || t!("묻지 않고 할 것의 한 줄을 취소한다(글은 목록에 보인 그대로)"),
            model: false,
        },
    ],
    bare: Bare::Run,
    autostart: super::registry::Autostart::Yes,
    run,
};

fn number(s: &str) -> Result<u32, Fail> {
    s.parse::<u32>()
        .map_err(|_| Fail::usage(t!("번호는 숫자여야 합니다: {s}", s = s)))
}

fn parse(a: &[String]) -> Result<(CuratorOp, bool), Fail> {
    let (verb, rest) = match a.first() {
        Some(v) if !v.starts_with("--") => (v.as_str(), &a[1..]),
        _ => ("", a),
    };
    let by_opt = [value("--by")];
    Ok(match verb {
        "" => {
            let p = args::parse("curator", rest, &[flag("--json")])?;
            p.exactly(0, t!("curator [--json]"))?;
            (CuratorOp::Status, p.flag("--json"))
        }
        "run" => {
            let p = args::parse("curator run", rest, &by_opt)?;
            p.exactly(0, t!("curator run [--by <이름>]"))?;
            (
                CuratorOp::Run {
                    by: p.value("--by"),
                },
                false,
            )
        }
        "allow" => {
            let usage = t!("curator allow <무엇> [--by <이름>]");
            let p = args::parse("curator allow", rest, &by_opt)?;
            if p.positional.is_empty() {
                return Err(Fail::usage(t!("사용법: dndr {usage}", usage = usage)));
            }
            (
                CuratorOp::Allow {
                    what: p.positional.join(" "),
                    by: p.value("--by"),
                },
                false,
            )
        }
        "rule" => {
            let usage = t!(
                "curator rule <규칙 한 줄> [--replaces <옛 줄>] [--file <회사 규칙 파일>] [--for all|role] [--why <까닭>] [--by <이름>]"
            );
            let p = args::parse(
                "curator rule",
                rest,
                &[
                    value("--replaces"),
                    value("--file"),
                    value("--by"),
                    value("--for"),
                    value("--why"),
                ],
            )?;
            if p.positional.is_empty() {
                return Err(Fail::usage(t!("사용법: dndr {usage}", usage = usage)));
            }
            let whom = match p.value("--for").as_deref() {
                None => None,
                Some(w @ ("all" | "role")) => Some(dendra_core::proto::curator::Whom {
                    role: w == "role",
                    why: p.value("--why").unwrap_or_default(),
                }),
                Some(_) => return Err(Fail::usage(t!("사용법: dndr {usage}", usage = usage))),
            };
            (
                CuratorOp::Rule {
                    text: p.positional.join(" "),
                    file: p.value("--file"),
                    replaces: p.value("--replaces"),
                    by: p.value("--by"),
                    node: None,
                    whom,
                },
                false,
            )
        }
        "fact" => {
            let usage = t!(
                "curator fact [<이름> <값> ...] [--tried <이름> <결과> ...] [--company|--team] [--by <이름>]"
            );
            let at = rest.iter().position(|a| a == "--tried");
            let (head, tail) = match at {
                Some(at) => (&rest[..at], &rest[at + 1..]),
                None => (rest, &rest[rest.len()..]),
            };
            let opts = [value("--by"), flag("--company"), flag("--team")];
            let p = args::parse("curator fact", head, &opts)?;
            let t = args::parse("curator fact", tail, &opts)?;
            let n = p.positional.len() + t.positional.len();
            if n == 0 || p.positional.len() % 2 != 0 || t.positional.len() % 2 != 0 {
                return Err(Fail::usage(t!("사용법: dndr {usage}", usage = usage)));
            }
            let pairs = |v: &[String]| -> Vec<(String, String)> {
                v.chunks(2).map(|c| (c[0].clone(), c[1].clone())).collect()
            };
            (
                CuratorOp::Fact {
                    pairs: pairs(&p.positional),
                    tried: pairs(&t.positional),
                    by: p.value("--by").or_else(|| t.value("--by")),
                    node: None,
                    company: p.flag("--company") || t.flag("--company"),
                    team: p.flag("--team") || t.flag("--team"),
                },
                false,
            )
        }
        "approve" | "reject" | "undo" | "confirm" | "refuse" => {
            let usage = t!("curator {verb} <번호> [--by <이름>]", verb = verb);
            let opts: &[_] = match verb {
                "approve" => &[value("--word"), value("--by")],
                "confirm" => &[value("--replaces"), value("--word"), value("--by")],
                _ => &by_opt,
            };
            let p = args::parse(&usage, rest, opts)?;
            let id = number(&p.exactly(1, &usage)?[0])?;
            let by = p.value("--by");
            let word = || matches!(verb, "approve" | "confirm").then(|| p.value("--word"));
            let op = match verb {
                "approve" | "reject" => CuratorOp::Decide {
                    id,
                    approve: verb == "approve",
                    confirm: word().flatten(),
                    by,
                },
                "undo" => CuratorOp::Undo { id, by },
                _ => CuratorOp::Confirm {
                    id,
                    approve: verb == "confirm",
                    replaces: (verb == "confirm").then(|| p.value("--replaces")).flatten(),
                    confirm: word().flatten(),
                    by,
                },
            };
            (op, false)
        }
        "revoke" => {
            let usage = t!("curator revoke <줄> <글> [--by <이름>]");
            let p = args::parse("curator revoke", rest, &by_opt)?;
            if p.positional.len() < 2 {
                return Err(Fail::usage(t!("사용법: dndr {usage}", usage = usage)));
            }
            (
                CuratorOp::Revoke {
                    line: number(&p.positional[0])?,
                    what: p.positional[1..].join(" "),
                    by: p.value("--by"),
                },
                false,
            )
        }
        v => return Err(Fail::usage(t!("알 수 없는 curator 동작: {v}", v = v))),
    })
}

fn usd(v: Option<f64>) -> String {
    v.map(|n| format!("${n:.2}")).unwrap_or_else(|| "-".into())
}

fn state_label(s: &str) -> &str {
    match s {
        "done" => t!("스스로 함"),
        "applied" => t!("수락해 반영"),
        "rejected" => t!("거절됨"),
        "undone" => t!("되돌림"),
        "waiting" => t!("제안"),
        "confirm" => t!("확인 기다림"),
        other => other,
    }
}

fn cause_label(c: &str) -> &str {
    match c {
        "schedule" => t!("하루 정리, 사람 없이"),
        "ready" => t!("하루 정리, 사람이 시작"),
        "person" => t!("정리하기"),
        other => other,
    }
}

fn text(v: &View, out: &mut dyn Output) {
    for n in &v.notices {
        out.note(n);
    }
    match &v.estimate {
        Some(e) => out.line(&t!(
            "다음 정리: 지식 파일 {files}개, 예상 {usd} ({model}), 사람 없이 돌 때 상한 {cap}{left}",
            files = e.files,
            usd = usd(Some(e.usd)),
            model = e.model,
            cap = usd(Some(e.cap_usd)),
            left = if e.left_after > 0 {
                t!(", 다음 차례로 {n}개", n = e.left_after)
            } else {
                String::new()
            }
        )),
        None => out.line(t!("연결된 지식 저장소가 없습니다.")),
    }
    if v.running {
        out.line(t!("지금 정리하는 중입니다."));
    }
    if let Some(r) = v.ready {
        out.line(&t!(
            "하루 정리가 시작 기다림(준비 {r})에 있습니다. `dndr schedule start {r}`로 시작합니다.",
            r = r
        ));
    }
    if let Some(l) = &v.last {
        out.line(&t!(
            "지난 정리 {at} ({cause}): 실제 {cost}, 예상 {estimate}. {summary}",
            at = local_short(&l.at),
            cause = cause_label(&l.cause),
            cost = usd(l.cost_usd),
            estimate = usd(l.estimate_usd),
            summary = l.summary
        ));
        for r in &l.refused {
            out.line(&t!("  받지 않음: {r}", r = r));
        }
    }
    let mut any = false;
    for i in v
        .items
        .iter()
        .filter(|i| matches!(i.state.as_str(), "waiting" | "confirm"))
    {
        if !any {
            out.line(t!("기다리는 것:"));
            any = true;
        }
        let kind = if i.state == "confirm" {
            t!("확인 기다림")
        } else {
            t!("제안")
        };
        out.line(&format!(
            "  {} [{kind}] {} — {}",
            i.id,
            named(&i.what),
            i.why
        ));
        if let dendra_core::proto::curator::Change::Add { line, .. } = &i.change {
            out.line(&t!("      넣을 글(파일 끝): - {line}", line = line));
        }
        if let dendra_core::proto::curator::Change::Combine { lines, line, .. } = &i.change {
            for old in lines {
                out.line(&t!("      지금 있는 줄: - {line}", line = old));
            }
            out.line(&t!("      합친 줄: - {line}", line = line));
        }
        if let dendra_core::proto::curator::Change::Facts { lines } = &i.change {
            for l in lines {
                match l.lands_on() {
                    Some(o) => out.line(&t!(
                        "      - {name}: {value} (역할 {role})",
                        name = l.name,
                        value = l.value,
                        role = o
                    )),
                    None => out.line(&format!("      - {}: {}", l.name, l.value)),
                }
                if let Some(old) = &l.old {
                    out.line(&t!("      지금 있는 비슷한 줄: - {line}", line = old));
                }
                if let Some(old) = l.old_company.as_ref().filter(|o| l.old.as_ref() != Some(o)) {
                    out.line(&t!("      회사 전체의 같은 이름 줄: - {line}", line = old));
                }
            }
        }
        if let Some(n) = &i.near {
            out.line(&t!("      지금 있는 비슷한 줄: - {line}", line = n.line));
        }
        if i.word {
            out.line(t!(
                "      받으려면 --word 뒤에 \"수락\"(영어 화면은 \"accept\")을 붙입니다."
            ));
        }
        for a in &i.asked {
            out.line(&t!("      근거(사람이 한 말): \"{a}\"", a = a));
        }
        if i.reworded {
            out.line(t!(
                "      에이전트가 다듬어 적은 문장입니다. 하신 말씀과 뜻이 같은지 보십시오."
            ));
        }
        if let Some(g) = &i.agreed {
            out.line(&t!(
                "      앞 답에서 에이전트가 쓴 문장: \"{said}\" / 사람의 대답: \"{yes}\"",
                said = g.said,
                yes = g.yes
            ));
        }
        if let Some(a) = &i.ask {
            out.line(&t!("      묻는 까닭: {a}", a = a));
        }
    }
    for i in v
        .items
        .iter()
        .filter(|i| !matches!(i.state.as_str(), "waiting" | "confirm"))
        .take(10)
    {
        out.line(&format!(
            "  {} [{}] {} — {} ({})",
            i.id,
            state_label(&i.state),
            named(&i.what),
            i.why,
            local_short(i.decided_at.as_deref().unwrap_or(&i.at))
        ));
    }
    out.line(&t!("묻지 않고 할 것 {n}줄:", n = v.no_ask.len()));
    for l in &v.no_ask {
        out.line(&t!(
            "  {line}. {what} (허락: {by}, {date}){always}",
            line = l.line,
            what = l.what,
            by = l.by,
            date = l.date,
            always = l
                .always_ask
                .as_deref()
                .map(|a| t!(" — 늘 묻는 일({a})이라 매번 묻습니다", a = a))
                .unwrap_or_default()
        ));
    }
}

fn find_words(a: &[String]) -> Option<String> {
    match a {
        [verb, find, words @ ..] if verb == "fact" && find == "find" && !words.is_empty() => {
            Some(words.join(" "))
        }
        _ => None,
    }
}

fn run(a: &[String], ctx: &mut Ctx) -> Result<(), Fail> {
    if let Some(word) = find_words(a) {
        return match ctx.daemon.request(&Request::FactFind { word })? {
            Response::CardFound { lines } => {
                lines.iter().for_each(|l| ctx.out.line(l));
                Ok(())
            }
            other => Err(unexpected(other)),
        };
    }
    let (op, json) = parse(a)?;
    let brief = matches!(op, CuratorOp::Fact { .. });
    match ctx.daemon.request(&Request::Curator { op })? {
        Response::Curator { view } => ctx.out.show(json, &*view, |v, o| {
            if brief {
                v.notices.iter().for_each(|n| o.note(n));
            } else {
                text(v, o);
            }
        }),
        other => Err(unexpected(other)),
    }
}

fn named(what: &str) -> String {
    dendra_core::personal::names::said(dendra_core::lang::ui(), None, what)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn 수첩_찾기는_읽기_요청이다() {
        assert_eq!(
            find_words(&s(&["fact", "find", "점검", "시간"])).as_deref(),
            Some("점검 시간")
        );
        assert_eq!(find_words(&s(&["fact", "find"])), None);
        assert_eq!(find_words(&s(&["fact", "전화", "1"])), None);
    }

    #[test]
    fn curator_인자를_명령줄에서_읽는다() {
        assert_eq!(parse(&[]).unwrap(), (CuratorOp::Status, false));
        assert_eq!(parse(&s(&["--json"])).unwrap(), (CuratorOp::Status, true));
        assert_eq!(
            parse(&s(&["allow", "오타", "고치기", "--by", "김 대리"]))
                .unwrap()
                .0,
            CuratorOp::Allow {
                what: "오타 고치기".into(),
                by: Some("김 대리".into())
            }
        );
        assert_eq!(
            parse(&s(&[
                "rule",
                "끝에",
                "'골목커피 드림'",
                "--file",
                "company/style/README.md"
            ]))
            .unwrap()
            .0,
            CuratorOp::Rule {
                text: "끝에 '골목커피 드림'".into(),
                file: Some("company/style/README.md".into()),
                replaces: None,
                by: None,
                node: None,
                whom: None,
            }
        );
        assert_eq!(parse(&s(&["rule"])).unwrap_err().code(), 2);
        assert_eq!(
            parse(&s(&["approve", "3"])).unwrap().0,
            CuratorOp::Decide {
                id: 3,
                approve: true,
                confirm: None,
                by: None
            }
        );
        assert_eq!(
            parse(&s(&["refuse", "4"])).unwrap().0,
            CuratorOp::Confirm {
                id: 4,
                approve: false,
                replaces: None,
                confirm: None,
                by: None
            }
        );
        assert_eq!(
            parse(&s(&["revoke", "2", "세션", "최신화"])).unwrap().0,
            CuratorOp::Revoke {
                line: 2,
                what: "세션 최신화".into(),
                by: None
            }
        );
        for bad in [
            s(&["approve"]),
            s(&["approve", "x"]),
            s(&["allow"]),
            s(&["revoke", "1"]),
            s(&["delete", "1"]),
            s(&["run", "--model", "opus"]),
        ] {
            assert_eq!(parse(&bad).unwrap_err().code(), 2, "{bad:?}");
        }
        assert!(GROUP.calls_model("run"));
        for v in ["", "allow", "approve", "undo", "confirm", "revoke"] {
            assert!(!GROUP.calls_model(v), "{v}");
        }
    }
}
