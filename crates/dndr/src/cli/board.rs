use dendra_core::board::sync::{MAX_EVERY, MIN_EVERY, SyncOp, SyncView};
use dendra_core::proto::{Request, Response};
use dendra_core::t;

use super::args::{self, flag, value};
use super::client::Daemon;
use super::fail::unexpected;
use super::output::Output;
use super::registry::{Bare, Command, Group, Section};
use super::render::one_line;
use super::{Ctx, Fail};

pub static GROUP: Group = Group {
    name: "board",
    section: Section::Work,
    about: || t!("회사 작업판 자동 맞추기"),
    commands: &[Command {
        verb: "sync",
        usage: || t!("board sync on|off|now|status [--every <초>] [--json]"),
        about: || {
            t!(
                "회사 저장소의 작업판 갈래(dendra/board)와 이 PC의 카드를 자동으로 맞춘다.\n\
                on은 켜고(처음이면 갈래를 만들고 카드를 옮겨 담는다), off는 끈다(바꾸기는 이 PC에 쌓인다).\n\
                now는 지금 한 번 맞춘다. status는 마지막으로 맞춘 시각과 올리지 못한 바꾸기를 보인다.\n\
                --every는 창이 열려 있을 때 확인하는 주기(초, 기본 30, 10에서 3600까지). 창이 모두 닫히면 5분이다.\n\
                에이전트 턴 안에서는 status만 된다."
            )
        },
        model: false,
    }],
    bare: Bare::Help,
    autostart: super::registry::Autostart::Yes,
    run,
};

#[derive(Debug, PartialEq, Eq)]
struct Cmd {
    op: SyncOp,
    json: bool,
}

fn parse(a: &[String]) -> Result<Cmd, Fail> {
    let usage = t!("board sync on|off|now|status [--every <초>] [--json]");
    let (verb, rest) = a
        .split_first()
        .ok_or_else(|| Fail::usage(t!("board 뒤에 동작이 필요합니다")))?;
    if verb != "sync" {
        return Err(Fail::usage(t!(
            "알 수 없는 board 동작: {other}",
            other = verb
        )));
    }
    let p = args::parse("board sync", rest, &[value("--every"), flag("--json")])?;
    let what = p.exactly(1, usage)?[0].clone();
    let every = match p.value("--every") {
        Some(v) => {
            let n = v
                .parse::<u64>()
                .map_err(|_| Fail::usage(t!("--every는 초를 숫자로 적습니다: {v}", v = v)))?;
            if n < MIN_EVERY {
                return Err(Fail::usage(t!(
                    "주기는 {min}초보다 짧게 할 수 없습니다.",
                    min = MIN_EVERY
                )));
            }
            if n > MAX_EVERY {
                return Err(Fail::usage(t!(
                    "주기는 {max}초보다 길게 할 수 없습니다.",
                    max = MAX_EVERY
                )));
            }
            Some(n)
        }
        None => None,
    };
    let op = match what.as_str() {
        "on" => SyncOp::On { every },
        "off" | "now" | "status" if every.is_some() => {
            return Err(Fail::usage(t!("--every는 on과 함께만 씁니다.")));
        }
        "off" => SyncOp::Off,
        "now" => SyncOp::Now,
        "status" => SyncOp::Status,
        other => {
            return Err(Fail::usage(t!(
                "알 수 없는 board sync 동작: {other}",
                other = other
            )));
        }
    };
    Ok(Cmd {
        op,
        json: p.flag("--json"),
    })
}

fn run(a: &[String], ctx: &mut Ctx) -> Result<(), Fail> {
    execute(parse(a)?, ctx.daemon, ctx.out)
}

fn execute(cmd: Cmd, daemon: &dyn Daemon, out: &mut dyn Output) -> Result<(), Fail> {
    match daemon.request(&Request::BoardSync { op: cmd.op })? {
        Response::BoardSync { view } => out.show(cmd.json, &*view, text),
        other => Err(unexpected(other)),
    }
}

fn text(v: &SyncView, out: &mut dyn Output) {
    for n in &v.notices {
        out.line(&one_line(n));
    }
    if !v.available {
        out.line(t!(
            "작업판 자동 맞추기: 쓸 수 없음(회사 저장소에 이어진 지식 저장소가 없습니다)"
        ));
        return;
    }
    out.line(&if v.on {
        t!(
            "작업판 자동 맞추기: 켜짐(창이 열려 있으면 {every}초마다, 지금 주기 {now}초, PC 표시 {pc})",
            every = v.every_secs,
            now = v.interval_secs,
            pc = one_line(&v.pc)
        )
    } else {
        t!("작업판 자동 맞추기: 꺼짐").to_string()
    });
    out.line(&t!(
        "마지막으로 맞춘 시각: {at}",
        at = v
            .synced_at
            .as_deref()
            .map(dendra_core::clock::local_short)
            .unwrap_or_else(|| t!("아직 없음").to_string())
    ));
    if v.pending + v.waiting_turn > 0 {
        out.line(&t!(
            "아직 올리지 않은 바꾸기: {n}개(턴이 끝나기를 기다리는 것 {m}개)",
            n = v.pending + v.waiting_turn,
            m = v.waiting_turn
        ));
    }
    if let Some(b) = &v.banner {
        out.line(&one_line(b));
    }
    if let Some(e) = v.error.as_deref().filter(|_| v.banner.is_none()) {
        out.line(&t!("마지막 오류: {e}", e = one_line(e)));
    }
    for d in &v.told {
        out.line(&one_line(&d.message));
    }
    for d in &v.dropped {
        out.line(&t!(
            "넣지 않은 바꾸기(카드 {no}): {msg}",
            no = format!("{:03}", d.card),
            msg = one_line(&d.message)
        ));
    }
    for p in &v.presence {
        if p.cards.is_empty() {
            continue;
        }
        let cards: Vec<String> = p.cards.iter().map(|c| format!("{:03}", c.card)).collect();
        out.line(&t!(
            "작업 중: {name}({pc}) 카드 {cards}",
            name = one_line(&p.name),
            pc = one_line(&p.pc),
            cards = cards.join(", ")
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
    fn 주기는_10초보다_짧게_못_하고_on에만_붙는다() {
        assert_eq!(
            parse(&s(&["sync", "on", "--every", "15"])).unwrap(),
            Cmd {
                op: SyncOp::On { every: Some(15) },
                json: false
            }
        );
        assert_eq!(
            parse(&s(&["sync", "status", "--json"])).unwrap(),
            Cmd {
                op: SyncOp::Status,
                json: true
            }
        );
        assert_eq!(
            parse(&s(&["sync", "on", "--every", "9"]))
                .unwrap_err()
                .code(),
            2
        );
        assert_eq!(
            parse(&s(&["sync", "now", "--every", "30"]))
                .unwrap_err()
                .code(),
            2
        );
        assert_eq!(
            parse(&s(&["sync", "on", "--every", "3600"])).unwrap().op,
            SyncOp::On { every: Some(3600) }
        );
        for v in ["3601", "18446744073709551615", "18446744073709551616", "-1"] {
            assert_eq!(
                parse(&s(&["sync", "on", "--every", v])).unwrap_err().code(),
                2,
                "{v}"
            );
        }
        assert_eq!(parse(&s(&["sync", "go"])).unwrap_err().code(), 2);
        assert_eq!(parse(&s(&["sync"])).unwrap_err().code(), 2);
        assert_eq!(parse(&s(&["pull"])).unwrap_err().code(), 2);
    }

    #[test]
    fn 받은_글의_제어_문자를_찍지_않는다() {
        let bad = "가\u{1b}[2J\r\n나\u{7}";
        let v = SyncView {
            available: true,
            on: true,
            pc: format!("pc{bad}"),
            banner: Some(format!("머리 {bad}")),
            notices: vec![format!("알림 {bad}")],
            dropped: vec![dendra_core::board::sync::Dropped {
                id: 1,
                card: 2,
                message: format!("버림 {bad}"),
                node: None,
                at: String::new(),
            }],
            presence: vec![dendra_core::board::sync::Presence {
                name: format!("이름 {bad}"),
                pc: "a1b2c3d4".into(),
                cards: vec![dendra_core::board::sync::PresenceCard {
                    card: 2,
                    kind: "work".into(),
                    since: String::new(),
                }],
                at: String::new(),
            }],
            ..SyncView::default()
        };
        let mut out = super::super::output::Captured::default();
        text(&v, &mut out);
        assert!(out.out.contains("알림 가"), "{}", out.out);
        for line in out.out.lines() {
            assert!(!line.chars().any(|c| c.is_control()), "{line:?}");
        }
        assert_eq!(out.out.lines().count(), out.out.matches('\n').count());
    }
}
