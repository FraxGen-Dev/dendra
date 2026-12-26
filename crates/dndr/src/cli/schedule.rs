use dendra_core::proto::{Request, Response};
use dendra_core::store::{ReadyRun, Schedule};
use dendra_core::t;
use serde::Serialize;

use super::args::{self, flag, value};
use super::client::Daemon;
use super::fail::unexpected;
use super::output::Output;
use super::registry::{Bare, Command, Group, Section};
use super::{Ctx, Fail};

pub static GROUP: Group = Group {
    name: "schedule",
    section: Section::Work,
    about: || t!("예약과 시작 기다림: 정한 시각에 보낸다(구독 로그인이면 준비만 하고 사람이 시작)"),
    commands: &[
        Command {
            verb: "add",
            usage: || {
                t!(
                    "schedule add (--card <번호> | --node <id>) --at <시각> [--every <간격>] [--permission <방식>]\n\
                    \x20      [--auth login|api_key] [--model <모델>] [--budget <달러>] [--max-runs <수>]\n\
                    \x20      [--expires <날짜>] [--json] [--] <메시지>"
                )
            },
            about: || {
                t!(
                    "카드나 세션에 예약을 건다. 그 시각에 데몬이 본인의 claude를 띄워 메시지를 보낸다.\n\
                    --at은 이 PC의 시각(`2026-12-14 09:00`, 또는 `09:00` = 오늘, 지났으면 내일).\n\
                    --every는 `30m`, `2h`, `1d`, `1w`(가장 짧게 10분). 없으면 한 번.\n\
                    --max-runs는 반복 예약이 돌 횟수, --expires는 만료(`2026-12-31`이면 그날 끝까지, 또는 --at과 같은\n\
                    꼴). 닿으면 예약을 끄고(지우지 않는다) 마지막 결과에 까닭을 적는다. 때가 되어 가져간 것은 모두 한\n\
                    번으로 센다(돌렸거나, 시작 기다림으로 준비했거나, 하루 상한 때문에 돌리지 않은 것).\n\
                    --permission은 허락 요청에 답할 사람이 없을 때의 권한 방식이다. 기본 dontAsk: 허락을 물어야 하는\n\
                    호출은 묻지 않고 거절한다. 다만 회사 설정과 작업 폴더의 `.claude/settings.json` 허용 규칙과 훅,\n\
                    설치한 확장은 사람 없이도 그대로 적용되어 일부 호출을 허락할 수 있다.\n\
                    쓸 수 있는 것: dontAsk, manual, plan, acceptEdits.\n\
                    --auth는 기본 login(API 키를 쓰지 않는다: 본인 구독 로그인, 회사가 정한 클라우드 사업자).\n\
                    구독 로그인이면 그 시각에 준비만 하고 \"시작 기다림\"으로 올린다. 사람이 `dndr schedule start`나\n\
                    웹 화면에서 한 번 눌러 시작한다. 클라우드 사업자면 사람 없이 돈다.\n\
                    api_key면 데몬 환경의 ANTHROPIC_API_KEY를 쓰고 사람 없이 돈다(값은 보지 않는다).\n\
                    --budget은 한 번 실행의 비용 상한(달러). 없으면 회사 설정의 \"예약 한 번 비용(USD)\"(기본 0.5).\n\
                    사람 없이 도는 예약(API 키, 클라우드 사업자)은 최근 24시간 횟수와 비용에 상한이 있다\n\
                    (company/rules/unattended.md). 에이전트 턴 안에서는 예약을 걸지 않는다.\n\
                    실행마다 작업 대장에 인증 종류와 일으킨 쪽(예약)이 남는다."
                )
            },
            model: true,
        },
        Command {
            verb: "list",
            usage: || t!("schedule list [--json]"),
            about: || {
                t!(
                    "예약 목록(다음 실행 시각, 반복, 인증, 권한 방식, 돈 횟수와 상한, 마지막 결과)과 시작 기다림"
                )
            },
            model: false,
        },
        Command {
            verb: "rm",
            usage: || t!("schedule rm <예약 번호>"),
            about: || t!("예약을 지운다. 이미 돈 실행의 대장 줄과 시작 기다림은 그대로다."),
            model: false,
        },
        Command {
            verb: "start",
            usage: || t!("schedule start <준비 번호>"),
            about: || {
                t!(
                    "시작 기다림 하나를 시작한다(구독 로그인이라 준비만 한 예약이나 넘기기). 준비한 메시지와 권한 방식,\n\
                    비용 상한 그대로 보낸다. 넘기기면 넘기는 횟수와 비용 상한, 사람 승인을 다시 본 뒤 카드를 진행으로\n\
                    옮긴다. 작업 대장에는 사람이 시작한 것과 근거(`예약 3에서 준비됨`)가 남는다. 바로 돌아온다."
                )
            },
            model: true,
        },
        Command {
            verb: "skip",
            usage: || t!("schedule skip <준비 번호>"),
            about: || t!("시작 기다림 하나를 시작하지 않고 치운다."),
            model: false,
        },
        Command {
            verb: "trigger",
            usage: || {
                t!("schedule trigger --from <보낸 쪽> (--card <번호> | --node <id>) [--] <메시지>")
            },
            about: || {
                t!(
                    "남의 트리거(외부 웹훅, 동료 요청)를 받아 사람 없이 돌린다. 데몬 환경에 ANTHROPIC_API_KEY가 있을\n\
                    때만 받고 API 키로만 돈다(한 사람의 구독을 남의 요청에 쓰지 않는다). 한 번 비용과 최근\n\
                    24시간 횟수·비용에 상한이 있다(company/rules/unattended.md). 바로 돌아오고 결과는 작업 대장에\n\
                    남는다(일으킨 쪽: 트리거, 출처: --from)."
                )
            },
            model: true,
        },
    ],
    bare: Bare::Help,
    autostart: super::registry::Autostart::Yes,
    run,
};

#[derive(Debug)]
enum Cmd {
    Add(Request, bool),
    List(bool),
    Remove(i64),
    Start(i64),
    Skip(i64),
    Trigger(Request),
}

fn target(p: &args::Parsed) -> Result<(Option<i64>, Option<u32>), Fail> {
    let node = p.value("--node").map(|n| args::node_id(&n)).transpose()?;
    let card = p
        .value("--card")
        .map(|n| args::card_number(&n))
        .transpose()?;
    match (node, card) {
        (Some(_), Some(_)) => Err(Fail::usage(t!("--card와 --node 중 하나만 줍니다"))),
        (None, None) => Err(Fail::usage(t!(
            "보낼 곳이 필요합니다: --card <번호> 또는 --node <id>"
        ))),
        t => Ok(t),
    }
}

fn message(p: &args::Parsed, usage: &str) -> Result<String, Fail> {
    if p.positional.is_empty() {
        return Err(Fail::usage(t!(
            "보낼 메시지가 필요합니다. 사용법: dndr {usage}",
            usage = usage
        )));
    }
    Ok(p.positional.join(" "))
}

fn parse(a: &[String]) -> Result<Cmd, Fail> {
    let (verb, rest) = a
        .split_first()
        .ok_or_else(|| Fail::usage(t!("schedule 뒤에 동작이 필요합니다")))?;
    match verb.as_str() {
        "add" => {
            let p = args::parse(
                "schedule add",
                rest,
                &[
                    value("--card"),
                    value("--node"),
                    value("--at"),
                    value("--every"),
                    value("--permission"),
                    value("--auth"),
                    value("--model"),
                    value("--budget"),
                    value("--max-runs"),
                    value("--expires"),
                    flag("--json"),
                ],
            )?;
            let max_runs = p
                .value("--max-runs")
                .map(|v| {
                    v.trim().parse::<u32>().map_err(|_| {
                        Fail::usage(t!("--max-runs는 1 이상의 숫자여야 합니다: {v}", v = v))
                    })
                })
                .transpose()?;
            let (node_id, card) = target(&p)?;
            let at = p
                .value("--at")
                .ok_or_else(|| Fail::usage(t!("예약 시각이 필요합니다: --at <시각>")))?;
            Ok(Cmd::Add(
                Request::ScheduleAdd {
                    node_id,
                    card,
                    at,
                    every: p.value("--every"),
                    message: message(&p, t!("schedule add … <메시지>"))?,
                    permission: p.value("--permission"),
                    auth: p.value("--auth"),
                    model: p.value("--model"),
                    budget_usd: p.value("--budget"),
                    max_runs,
                    expires: p.value("--expires"),
                },
                p.flag("--json"),
            ))
        }
        "list" => {
            let p = args::parse("schedule list", rest, &[flag("--json")])?;
            p.exactly(0, "schedule list [--json]")?;
            Ok(Cmd::List(p.flag("--json")))
        }
        "rm" => {
            let p = args::parse("schedule rm", rest, &[])?;
            let pos = p.exactly(1, t!("schedule rm <예약 번호>"))?;
            let id = pos[0]
                .parse::<i64>()
                .map_err(|_| Fail::usage(t!("예약 번호는 숫자여야 합니다: {n}", n = pos[0])))?;
            Ok(Cmd::Remove(id))
        }
        "start" | "skip" => {
            let usage = t!("schedule {verb} <준비 번호>", verb = verb);
            let p = args::parse(&usage, rest, &[])?;
            let pos = p.exactly(1, &usage)?;
            let id = pos[0]
                .parse::<i64>()
                .map_err(|_| Fail::usage(t!("준비 번호는 숫자여야 합니다: {n}", n = pos[0])))?;
            Ok(if verb == "start" {
                Cmd::Start(id)
            } else {
                Cmd::Skip(id)
            })
        }
        "trigger" => {
            let p = args::parse(
                "schedule trigger",
                rest,
                &[value("--from"), value("--card"), value("--node")],
            )?;
            let from = p.value("--from").ok_or_else(|| {
                Fail::usage(t!("보낸 쪽이 필요합니다: --from <웹훅이나 동료 이름>"))
            })?;
            let (node_id, card) = target(&p)?;
            Ok(Cmd::Trigger(Request::Trigger {
                from,
                node_id,
                card,
                message: message(&p, t!("schedule trigger … <메시지>"))?,
            }))
        }
        other => Err(Fail::usage(t!(
            "알 수 없는 schedule 동작: {other}",
            other = other
        ))),
    }
}

fn run(a: &[String], ctx: &mut Ctx) -> Result<(), Fail> {
    execute(parse(a)?, ctx.daemon, ctx.out)
}

fn execute(cmd: Cmd, daemon: &dyn Daemon, out: &mut dyn Output) -> Result<(), Fail> {
    match cmd {
        Cmd::Add(req, json) => match daemon.request(&req)? {
            Response::Schedules {
                schedules, notices, ..
            } => {
                out.show(json, schedules.as_slice(), list_text)?;
                for n in &notices {
                    out.note(n);
                }
                Ok(())
            }
            other => Err(unexpected(other)),
        },
        Cmd::List(json) => match daemon.request(&Request::ScheduleList)? {
            Response::Schedules {
                schedules, ready, ..
            } => out.show(json, &Listing { schedules, ready }, |l, out| {
                ready_text(&l.ready, out);
                list_text(&l.schedules, out);
            }),
            other => Err(unexpected(other)),
        },
        Cmd::Start(id) => match daemon.request(&Request::ReadyStart { id, by: None })? {
            Response::Started { node_id, notices } => {
                out.line(&t!("노드 {node_id}에서 시작했습니다.", node_id = node_id));
                for n in &notices {
                    out.note(n);
                }
                Ok(())
            }
            other => Err(unexpected(other)),
        },
        Cmd::Skip(id) => match daemon.request(&Request::ReadySkip { id, by: None })? {
            Response::Schedules { notices, .. } => {
                for n in &notices {
                    out.line(n);
                }
                Ok(())
            }
            other => Err(unexpected(other)),
        },
        Cmd::Remove(id) => match daemon.request(&Request::ScheduleRemove { id })? {
            Response::Schedules { notices, .. } => {
                for n in &notices {
                    out.line(n);
                }
                Ok(())
            }
            other => Err(unexpected(other)),
        },
        Cmd::Trigger(req) => match daemon.request(&req)? {
            Response::Started { node_id, notices } => {
                out.line(&t!(
                    "노드 {node_id}에서 사람 없이 시작했습니다.",
                    node_id = node_id
                ));
                for n in &notices {
                    out.note(n);
                }
                Ok(())
            }
            other => Err(unexpected(other)),
        },
    }
}

fn every(m: Option<i64>) -> String {
    match m {
        None => t!("한 번").into(),
        Some(m) if m % 10080 == 0 => t!("{n}주마다", n = m / 10080),
        Some(m) if m % 1440 == 0 => t!("{n}일마다", n = m / 1440),
        Some(m) if m % 60 == 0 => t!("{n}시간마다", n = m / 60),
        Some(m) => t!("{m}분마다", m = m),
    }
}

#[derive(Serialize)]
struct Listing {
    schedules: Vec<Schedule>,
    ready: Vec<ReadyRun>,
}

fn ready_text(list: &[ReadyRun], out: &mut dyn Output) {
    if list.is_empty() {
        return;
    }
    out.line(&t!(
        "시작 기다림 {n}개: `dndr schedule start <준비 번호>`로 시작한다.",
        n = list.len()
    ));
    for r in list {
        let target = match r.card {
            Some(c) => t!(
                "카드 {card}(노드 {node})",
                card = format!("{c:03}"),
                node = r.node_id
            ),
            None => t!("노드 {node}", node = r.node_id),
        };
        let first = r.message.lines().next().unwrap_or_default();
        let first: String = first.chars().take(60).collect();
        out.line(&t!(
            "  준비 {id} {source} {target} {mode} {at} | {first}",
            id = r.id,
            source = dendra_core::store::ready_source_label(&r.source_ref),
            target = target,
            mode = r.options.permission_mode.as_deref().unwrap_or("-"),
            at = dendra_core::clock::local_short(&r.created_at),
            first = first
        ));
    }
    out.line("");
}

fn list_text(list: &[Schedule], out: &mut dyn Output) {
    if list.is_empty() {
        out.line(t!("예약이 없습니다. `dndr schedule add`로 겁니다."));
    }
    for s in list {
        let target = match s.card {
            Some(c) => t!(
                "카드 {card}(노드 {node})",
                card = format!("{c:03}"),
                node = s.node_id
            ),
            None => t!("노드 {node}", node = s.node_id),
        };
        let auth = if s.auth == "api_key" {
            t!("API 키")
        } else {
            t!("본인 로그인")
        };
        let last = match (&s.last_at, &s.last_outcome) {
            (Some(at), Some(o)) => t!(
                "지난 실행 {at} {o}",
                at = dendra_core::clock::local_short(at),
                o = o
            ),
            _ => t!("아직 돌지 않음").into(),
        };
        let caps = match (s.max_runs, &s.expires_at) {
            (None, None) => String::new(),
            (m, x) => t!(
                " {runs}번{max}{expires}",
                runs = s.runs,
                max = m.map(|m| t!("/{m}번", m = m)).unwrap_or_default(),
                expires = x
                    .as_deref()
                    .map(|x| t!(" 만료 {x}", x = dendra_core::clock::local_short(x)))
                    .unwrap_or_default()
            ),
        };
        let next = match (&s.off_reason, &s.next_at) {
            (Some(_), _) => t!("(꺼짐)").to_string(),
            (None, Some(n)) => dendra_core::clock::local_short(n),
            (None, None) => t!("(끝남)").to_string(),
        };
        out.line(&t!(
            "{id} 다음 {next} {every} {target} {auth} {mode} {model}{budget}{caps} | {last}",
            id = s.id,
            next = next,
            every = every(s.every_minutes),
            target = target,
            auth = auth,
            mode = s.permission_mode,
            model = s.model.as_deref().unwrap_or("-"),
            budget = s
                .max_budget_cents
                .map(|c| t!(" 상한 ${usd}", usd = format!("{}.{:02}", c / 100, c % 100)))
                .unwrap_or_default(),
            caps = caps,
            last = last
        ));
        out.line(&format!("  {}", s.message.replace('\n', " ")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn 예약_인자() {
        let Cmd::Add(req, json) = parse(&s(&[
            "add",
            "--card",
            "7",
            "--at",
            "09:00",
            "--every",
            "1d",
            "--",
            "어제 일",
            "정리",
        ]))
        .unwrap() else {
            panic!()
        };
        assert!(!json);
        assert_eq!(
            req,
            Request::ScheduleAdd {
                node_id: None,
                card: Some(7),
                at: "09:00".into(),
                every: Some("1d".into()),
                message: "어제 일 정리".into(),
                permission: None,
                auth: None,
                model: None,
                budget_usd: None,
                max_runs: None,
                expires: None,
            }
        );
        let Cmd::Add(req, _) = parse(&s(&[
            "add",
            "--card",
            "7",
            "--at",
            "09:00",
            "--every",
            "1h",
            "--max-runs",
            "3",
            "--expires",
            "2026-12-31",
            "점검",
        ]))
        .unwrap() else {
            panic!()
        };
        let Request::ScheduleAdd {
            max_runs, expires, ..
        } = req
        else {
            panic!()
        };
        assert_eq!(
            (max_runs, expires.as_deref()),
            (Some(3), Some("2026-12-31"))
        );
        for bad in ["셋", "-1", ""] {
            assert_eq!(
                parse(&s(&[
                    "add",
                    "--card",
                    "7",
                    "--at",
                    "09:00",
                    "--every",
                    "1h",
                    "--max-runs",
                    bad,
                    "x"
                ]))
                .unwrap_err()
                .code(),
                2,
                "{bad}"
            );
        }
        assert_eq!(
            parse(&s(&["add", "--at", "09:00", "x"]))
                .unwrap_err()
                .code(),
            2
        );
        assert_eq!(
            parse(&s(&[
                "add", "--card", "1", "--node", "2", "--at", "9:00", "x"
            ]))
            .unwrap_err()
            .code(),
            2
        );
        assert_eq!(
            parse(&s(&["add", "--card", "1", "x"])).unwrap_err().code(),
            2
        );
        let Cmd::Trigger(req) =
            parse(&s(&["trigger", "--from", "웹훅 가", "--node", "3", "확인"])).unwrap()
        else {
            panic!()
        };
        assert_eq!(
            req,
            Request::Trigger {
                from: "웹훅 가".into(),
                node_id: Some(3),
                card: None,
                message: "확인".into()
            }
        );
        assert_eq!(
            parse(&s(&["trigger", "--node", "3", "확인"]))
                .unwrap_err()
                .code(),
            2
        );
        assert!(matches!(parse(&s(&["start", "4"])).unwrap(), Cmd::Start(4)));
        assert!(matches!(parse(&s(&["skip", "4"])).unwrap(), Cmd::Skip(4)));
        assert_eq!(parse(&s(&["start"])).unwrap_err().code(), 2);
        assert_eq!(parse(&s(&["start", "넷"])).unwrap_err().code(), 2);
    }
}
