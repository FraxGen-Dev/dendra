use dendra_core::proto::ask::{AskItem, AskOp, AskView};
use dendra_core::proto::{Request, Response};
use dendra_core::t;

use super::fail::unexpected;
use super::registry::{Bare, Command, Group, Section};
use super::{Ctx, Fail};

pub static GROUP: Group = Group {
    name: "ask",
    section: Section::Work,
    about: || t!("질문함(아직 답하지 않은 회사 설정 질문)"),
    commands: &[
        Command {
            verb: "",
            usage: || t!("ask [list]"),
            about: || t!("답하지 않은 질문, 답한 질문, 확인 기다림을 본다"),
            model: false,
        },
        Command {
            verb: "answer",
            usage: || t!("ask answer <질문 id> <답> [--by <이름>]"),
            about: || t!("답한다. 지식 저장소에 적고 커밋한다(되돌릴 수 있다)"),
            model: false,
        },
        Command {
            verb: "propose",
            usage: || t!("ask propose <질문 id> <답> [--by <이름>]"),
            about: || t!("답을 확인 기다림에 올린다. 사람이 확인하면 적힌다"),
            model: false,
        },
        Command {
            verb: "confirm",
            usage: || t!("ask confirm <번호> [--by <이름>]"),
            about: || t!("확인 기다림을 적는다"),
            model: false,
        },
        Command {
            verb: "reject",
            usage: || t!("ask reject <번호> [--by <이름>]"),
            about: || t!("확인 기다림을 버린다"),
            model: false,
        },
    ],
    bare: Bare::Run,
    autostart: super::registry::Autostart::Yes,
    run,
};

fn parse(a: &[String]) -> Result<AskOp, Fail> {
    match a.first() {
        Some(v)
            if !matches!(
                v.as_str(),
                "list" | "answer" | "propose" | "confirm" | "reject"
            ) =>
        {
            Err(Fail::usage(t!("알 수 없는 ask 동작: {v}", v = v)))
        }
        _ => AskOp::from_args(a).map_err(Fail::usage),
    }
}

fn line(x: &AskItem) -> String {
    let mut t = format!("  {}  {}", x.id, x.title);
    if let Some(v) = &x.value {
        t.push_str(&format!(": {v}"));
    }
    if let Some(s) = &x.sensitive {
        t.push_str(&t!("  (확인 필요: {s})", s = s));
    }
    if !x.options.is_empty() {
        let o: Vec<String> = x
            .options
            .iter()
            .map(|(id, l)| format!("{id}={l}"))
            .collect();
        t.push_str(&t!("\n      보기: {o}", o = o.join(" | ")));
    }
    if let Some(c) = &x.custom {
        t.push_str(&t!("\n      {c}: 보기에 없는 글을 그대로 적는다", c = c));
    }
    if x.undecided_ok {
        t.push_str(t!("\n      미정으로 둘 수 있다"));
    }
    if let (Some(b), Some(a)) = (&x.by, &x.at) {
        t.push_str(&t!(
            "\n      적은 쪽: {b}, {at}",
            b = b,
            at = dendra_core::clock::local_short(a)
        ));
    }
    t
}

pub fn render(v: &AskView) -> Vec<String> {
    let mut out = crate::onboard::qbox::done_lines(v);
    out.extend(v.notices.iter().cloned());
    out.push(t!("답하지 않은 질문 {n}개", n = v.open.len()));
    out.extend(v.open.iter().map(line));
    if !v.pending.is_empty() {
        out.push(t!("확인 기다림 {n}개", n = v.pending.len()));
        for p in &v.pending {
            out.push(t!(
                "  {no}. {title} ({id}): {current} → {value}  올린 쪽: {by}",
                no = p.no,
                title = p.title,
                id = p.id,
                current = p.current.as_deref().unwrap_or(t!("없음")),
                value = p.value,
                by = p.by
            ));
        }
    }
    out.push(t!("답한 질문 {n}개", n = v.answered.len()));
    out.extend(v.answered.iter().map(line));
    out
}

fn run(a: &[String], ctx: &mut Ctx) -> Result<(), Fail> {
    let op = parse(a)?;
    let list = op == AskOp::List;
    match ctx.daemon.request(&Request::Ask { op })? {
        Response::Questions { view } => {
            if list {
                for l in render(&view) {
                    ctx.out.line(&l);
                }
            } else {
                for d in crate::onboard::qbox::done_lines(&view) {
                    ctx.out.line(&d);
                }
                for n in &view.notices {
                    ctx.out.line(n);
                }
                ctx.out.line(&t!(
                    "답하지 않은 질문 {open}개, 확인 기다림 {pending}개",
                    open = view.open.len(),
                    pending = view.pending.len()
                ));
            }
            Ok(())
        }
        other => Err(unexpected(other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 인자_없는_ask는_목록이고_모르는_동작은_거절한다() {
        assert_eq!(parse(&[]).unwrap(), AskOp::List);
        assert!(parse(&["erase".to_string()]).is_err());
        let a: Vec<String> = ["answer", "tone", "formal"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert!(matches!(parse(&a).unwrap(), AskOp::Answer { .. }));
    }
}
