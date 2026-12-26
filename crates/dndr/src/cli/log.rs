use dendra_core::proto::{Request, Response};
use dendra_core::store::{LedgerEntry, LedgerSummary, TypeCount};
use dendra_core::t;

use super::args::{self, flag, value};
use super::client::Daemon;
use super::fail::unexpected;
use super::output::Output;
use super::registry::{Bare, Command, Group, Section};
use super::render::one_line;
use super::{Ctx, Fail};

pub static GROUP: Group = Group {
    name: "log",
    section: Section::Records,
    about: || t!("작업 대장(send 하나가 한 줄)"),
    commands: &[
        Command {
            verb: "list",
            usage: || t!("log [list] [--node <노드>] [--limit <줄 수>] [--json]"),
            about: || {
                t!(
                    "작업 대장을 출력한다. send 하나가 한 줄이다. 마지막 200줄이 기본이고 1000줄까지 된다.\n\
                    동작 없이 `dndr log`도 이것이다."
                )
            },
            model: false,
        },
        Command {
            verb: "show",
            usage: || t!("log show <id> [--json]"),
            about: || t!("대장 한 줄 전체(요청 내용, 건드린 파일 등)를 출력한다"),
            model: false,
        },
        Command {
            verb: "stats",
            usage: || t!("log stats [--json]"),
            about: || t!("유형별 횟수를 출력한다. 유형이 없는 줄은 (미분류)로 센다."),
            model: false,
        },
        Command {
            verb: "type",
            usage: || t!("log type <id> <유형>"),
            about: || {
                t!("비어 있는 유형을 채운다. 대장에서 고칠 수 있는 것은 이것뿐이고, 한 번만 된다.")
            },
            model: false,
        },
    ],
    bare: Bare::Run,
    autostart: super::registry::Autostart::Yes,
    run,
};

const LIMIT: u32 = 200;

const LIMIT_MAX: u32 = 1000;

#[derive(Debug)]
enum Cmd {
    List(Request, bool),
    Show(i64, bool),
    Stats(bool),
    Type(i64, String),
}

fn parse(a: &[String]) -> Result<Cmd, Fail> {
    let (verb, rest) = match a.split_first() {
        Some((v, rest)) if !v.starts_with('-') => (v.as_str(), rest),
        _ => ("list", a),
    };
    match verb {
        "list" => {
            let p = args::parse(
                "log list",
                rest,
                &[value("--node"), value("--limit"), flag("--json")],
            )?;
            p.exactly(
                0,
                t!("log [list] [--node <노드>] [--limit <줄 수>] [--json]"),
            )?;
            let node_id = match p.value("--node") {
                Some(n) => Some(args::node_id(&n)?),
                None => None,
            };
            let limit = match p.value("--limit") {
                None => LIMIT,
                Some(v) => v
                    .parse::<u32>()
                    .ok()
                    .filter(|n| (1..=LIMIT_MAX).contains(n))
                    .ok_or_else(|| {
                        Fail::usage(t!(
                            "--limit은 1부터 {max}까지의 숫자여야 합니다: {v}. \
                             응답은 한 줄(최대 1 MiB)이라 더 많이는 한 번에 받을 수 없습니다. \
                             --node로 나눠 보십시오.",
                            max = LIMIT_MAX,
                            v = v
                        ))
                    })?,
            };
            Ok(Cmd::List(
                Request::LedgerList {
                    node_id,
                    limit: Some(limit),
                },
                p.flag("--json"),
            ))
        }
        "show" => {
            let p = args::parse("log show", rest, &[flag("--json")])?;
            let id = &p.exactly(1, "log show <id> [--json]")?[0];
            Ok(Cmd::Show(args::ledger_id(id)?, p.flag("--json")))
        }
        "stats" => {
            let p = args::parse("log stats", rest, &[flag("--json")])?;
            p.exactly(0, "log stats [--json]")?;
            Ok(Cmd::Stats(p.flag("--json")))
        }
        "type" => {
            let p = args::parse("log type", rest, &[])?;
            let pos = p.exactly(2, t!("log type <id> <유형>"))?;
            Ok(Cmd::Type(args::ledger_id(&pos[0])?, pos[1].clone()))
        }
        other => Err(Fail::usage(t!(
            "알 수 없는 log 동작: {other}",
            other = other
        ))),
    }
}

fn run(a: &[String], ctx: &mut Ctx) -> Result<(), Fail> {
    execute(parse(a)?, ctx.daemon, ctx.out)
}

fn execute(cmd: Cmd, daemon: &dyn Daemon, out: &mut dyn Output) -> Result<(), Fail> {
    match cmd {
        Cmd::List(req, json) => match daemon.request(&req)? {
            Response::Ledger { entries, total } => {
                out.show(json, entries.as_slice(), list_text)?;
                if total > entries.len() as i64 {
                    out.note(&t!(
                        "dndr: 마지막 {n}줄만 보였습니다(전체 {total}줄). --limit으로 늘릴 수 있습니다.",
                        n = entries.len(),
                        total = total
                    ));
                }
                Ok(())
            }
            other => Err(unexpected(other)),
        },
        Cmd::Show(id, json) => match daemon.request(&Request::LedgerShow { id })? {
            Response::LedgerEntry { entry } => out.show(json, &*entry, entry_text),
            other => Err(unexpected(other)),
        },
        Cmd::Stats(json) => match daemon.request(&Request::LedgerStats)? {
            Response::LedgerStats { counts } => out.show(json, counts.as_slice(), stats_text),
            other => Err(unexpected(other)),
        },
        Cmd::Type(id, request_type) => {
            match daemon.request(&Request::LedgerSetType { id, request_type })? {
                Response::LedgerEntry { entry } => {
                    out.line(&t!(
                        "대장 {id}번의 유형을 '{kind}'(으)로 정했습니다.",
                        id = entry.id,
                        kind = entry.request_type.as_deref().unwrap_or_default()
                    ));
                    Ok(())
                }
                other => Err(unexpected(other)),
            }
        }
    }
}

pub fn cause_label(cause: &str) -> &str {
    match cause {
        "person" => t!("사람"),
        "schedule" => t!("예약"),
        "handoff" => t!("넘기기"),
        "trigger" => t!("트리거"),
        other => other,
    }
}

pub fn auth_label(auth: Option<&str>, env: Option<&str>) -> String {
    let kind = match auth {
        Some("login") => t!("구독 로그인"),
        Some("api_key") => t!("API 키"),
        Some("cloud") => t!("클라우드 사업자"),
        Some("profile") => t!("Anthropic 프로필"),
        Some(other) => other,
        None => t!("모름(이 칸이 생기기 전의 기록)"),
    };
    match env {
        Some(e) => t!("{kind} (환경 변수 {e})", kind = kind, e = e),
        None => kind.to_string(),
    }
}

fn seconds(ms: i64) -> String {
    t!("{s}초", s = format!("{:.1}", ms as f64 / 1000.0))
}

fn list_text(rows: &[LedgerSummary], out: &mut dyn Output) {
    for r in rows {
        let tokens = r
            .tokens
            .map(|t| t!("{t}토큰", t = t))
            .unwrap_or_else(|| t!("토큰 -").into());
        let cause = if r.cause == "person" {
            String::new()
        } else {
            format!(" ({})", cause_label(&r.cause))
        };
        out.line(&t!(
            "{id} {at} 노드 {node} {requester}{cause} [{kind}] {secs} {tokens} 파일 {files} {outcome}{error} {preview}",
            id = r.id,
            at = dendra_core::clock::local_short(&r.requested_at),
            node = r.node_id,
            requester = r.requester,
            cause = cause,
            kind = r.request_type.as_deref().unwrap_or("-"),
            secs = seconds(r.duration_ms),
            tokens = tokens,
            files = r.files,
            outcome = r.outcome,
            error = if r.is_error { t!("(오류)") } else { "" },
            preview = one_line(&r.request_preview)
        ));
    }
}

fn entry_text(e: &LedgerEntry, out: &mut dyn Output) {
    out.line(&t!("대장 {id}", id = e.id));
    out.line(&t!(
        "요청 시각   {at} (적은 시각 {recorded})",
        at = dendra_core::clock::local_short(&e.requested_at),
        recorded = dendra_core::clock::local_short(&e.recorded_at)
    ));
    out.line(&t!("요청자     {who}", who = e.requester));
    let mut by = t!("일으킨 쪽   {cause}", cause = cause_label(&e.run.cause));
    if let Some(r) = &e.run.cause_ref {
        by.push_str(&format!(" ({r})"));
    }
    out.line(&by);
    out.line(&t!(
        "인증       {auth}",
        auth = auth_label(e.run.auth.as_deref(), e.run.auth_env.as_deref())
    ));
    out.line(&t!(
        "모델       {model}",
        model = e.run.model.as_deref().unwrap_or("-")
    ));
    let mut node = t!("처리 노드   {node}", node = e.node_id);
    if let Some(t) = e.turn_id {
        node.push_str(&t!(", 턴 {t}", t = t));
    }
    if let Some(sid) = &e.session_id {
        node.push_str(&t!(", 세션 {sid}", sid = sid));
    }
    out.line(&node);
    out.line(&t!(
        "유형       {kind}",
        kind = e.request_type.as_deref().unwrap_or(t!("(없음)"))
    ));
    match e.duration_ms {
        Some(d) => out.line(&t!(
            "걸린 시간   {agent} (에이전트), {wall} (Dendra)",
            agent = seconds(d),
            wall = seconds(e.wall_ms)
        )),
        None => out.line(&t!(
            "걸린 시간   {wall} (Dendra)",
            wall = seconds(e.wall_ms)
        )),
    }
    match e.usage {
        Some(u) => out.line(&t!(
            "토큰       {total} (입력 {input}, 출력 {output}, 캐시 쓰기 {cache_write}, 캐시 읽기 {cache_read}){cost}",
            total = u.total(),
            input = u.input_tokens,
            output = u.output_tokens,
            cache_write = u.cache_creation_input_tokens,
            cache_read = u.cache_read_input_tokens,
            cost = match (e.cost_usd, e.cost_guessed, e.cost_session_usd) {
                (Some(c), _, _) if e.cost_unread => t!(
                    ", ${c} (앞선 비용을 읽지 못해 세션 누계 그대로)",
                    c = format!("{c:.4}")
                ),
                (Some(c), true, Some(s)) => t!(
                    ", ${c} (옛 기록: 적힌 세션 누계 ${s}에서 어림)",
                    c = format!("{c:.4}"),
                    s = format!("{s:.4}")
                ),
                (Some(c), _, _) => format!(", ${c:.4}"),
                (None, _, _) => t!(", 비용 알 수 없음").into(),
            }
        )),
        None if e.turn_id.is_some() && e.cost_usd.is_none() => {
            out.line(&format!("{}{}", t!("토큰       -"), t!(", 비용 알 수 없음")))
        }
        None => out.line(t!("토큰       -")),
    }
    out.line(&t!(
        "결과       {outcome}{error}",
        outcome = e.outcome,
        error = if e.is_error { t!(" (오류)") } else { "" }
    ));
    out.line(&t!(
        "건드린 파일 {n}개{why}",
        n = e.files.len(),
        why = if e.git_checked {
            ""
        } else {
            t!(" (git 저장소가 아니어서 도구 호출만 봤습니다)")
        }
    ));
    for f in &e.files {
        let by = match (f.tool, f.git) {
            (true, true) => t!("도구+git"),
            (true, false) => t!("도구"),
            (false, true) => "git",
            (false, false) => "?",
        };
        out.line(&format!("  [{by}] {}", f.path));
    }
    if !e.card_actions.is_empty() {
        out.line(&t!("에이전트의 카드 기록 {n}개", n = e.card_actions.len()));
        for a in &e.card_actions {
            out.line(&format!("  {a}"));
        }
    }
    out.line(t!("요청 내용:"));
    for l in e.request.lines() {
        out.line(&format!("  {l}"));
    }
    if !e.result_text.is_empty() {
        out.line(t!("결과 문장:"));
        for l in e.result_text.lines() {
            out.line(&format!("  {l}"));
        }
    }
}

fn stats_text(counts: &[TypeCount], out: &mut dyn Output) {
    for c in counts {
        out.line(&format!(
            "{}\t{}",
            c.request_type.as_deref().unwrap_or(t!("(미분류)")),
            c.count
        ));
    }
    out.line(&t!(
        "합계\t{n}",
        n = counts.iter().map(|c| c.count).sum::<i64>()
    ));
    if counts.iter().any(|c| c.request_type.is_none()) {
        out.line(t!(
            "(미분류)는 유형을 아직 붙이지 않은 요청입니다. 유형은 저절로 붙지 않습니다. `dndr log list`에서 번호를 보고 `dndr log type <id> <유형>`으로 붙이십시오."
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn 동작이_없으면_목록이고_옛_이름은_없다() {
        let Cmd::List(Request::LedgerList { limit, node_id }, false) = parse(&[]).unwrap() else {
            panic!()
        };
        assert_eq!((limit, node_id), (Some(LIMIT), None));
        let Cmd::List(Request::LedgerList { limit, .. }, true) =
            parse(&s(&["--limit", "5", "--json"])).unwrap()
        else {
            panic!()
        };
        assert_eq!(limit, Some(5));
        assert_eq!(parse(&s(&["--limit", "1001"])).unwrap_err().code(), 2);
        assert_eq!(parse(&s(&["set-type", "1", "버그"])).unwrap_err().code(), 2);
        assert!(matches!(
            parse(&s(&["type", "1", "버그 수정"])).unwrap(),
            Cmd::Type(1, t) if t == "버그 수정"
        ));
    }
}
