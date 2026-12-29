use dendra_core::board::{Card, Change, State};
use dendra_core::lang::{self, Lang};
use dendra_core::store::ServiceRepo;
use dendra_core::t;

use super::Fail;
use super::output::Output;

pub fn one_line(s: &str) -> String {
    dendra_core::board::plain_line(s)
}

pub fn state(s: State) -> &'static str {
    match lang::ui() {
        Lang::Ko => s.as_str(),
        Lang::En => match s {
            State::Waiting => "waiting",
            State::Doing => "doing",
            State::Review => "review",
            State::Blocked => "blocked",
            State::Done => "done",
            State::Cancelled => "canceled",
            State::Ended => "ended",
        },
    }
}

pub fn card_line(c: &Card) -> String {
    let state = c
        .state
        .map_or_else(|| format!("?{}", c.state_text), |s| state(s).to_string());
    let mut line = format!("{:03} [{state}] {}", c.number, one_line(&c.title));
    match (&c.service, &c.feature) {
        (Some(s), Some(f)) => line.push_str(&t!("  서비스 {s} / {f}", s = s, f = f)),
        (Some(s), None) => line.push_str(&t!("  서비스 {s}", s = s)),
        _ => {}
    }
    if let Some(r) = &c.role {
        line.push_str(&t!("  역할 {r}", r = r));
    }
    let done = c.conditions.iter().filter(|x| x.checked).count();
    line.push_str(&t!(
        "  조건 {done}/{all}",
        done = done,
        all = c.conditions.len()
    ));
    if let Some(n) = c.node_id {
        line.push_str(&t!("  노드 {n}", n = n));
    }
    if !c.warnings.is_empty() {
        line.push_str(&t!("  (경고 {n})", n = c.warnings.len()));
    }
    line
}

pub fn cards(cards: &[Card], out: &mut dyn Output) {
    if cards.is_empty() {
        out.line(t!("카드가 없습니다."));
    }
    for c in cards {
        out.line(&card_line(c));
    }
}

const TODO_CHARS: usize = 4000;

pub fn card(c: &Card, out: &mut dyn Output) {
    out.line(&t!(
        "카드 {no} {title}",
        no = format!("{:03}", c.number),
        title = c.title
    ));
    out.line(&t!("파일       {file}", file = c.file));
    out.line(&t!(
        "상태       {state}",
        state = c.state.map_or_else(
            || t!("알 수 없음 ({s})", s = c.state_text),
            |s| state(s).to_string()
        )
    ));
    match dendra_core::personal::done::put_state(&c.log) {
        Some((true, at)) => out.line(&t!(
            "회사 원본  {at}부터 회사 원본 폴더에 들어 있음",
            at = at
        )),
        Some((false, at)) => out.line(&t!("회사 원본  {at}에 다시 뺌. 지금 원본에 없음", at = at)),
        None => {}
    }
    let scope = match (&c.service, &c.feature) {
        (Some(s), Some(f)) => format!("{s} / {f}"),
        (Some(s), None) => s.clone(),
        _ => "-".into(),
    };
    out.line(&t!("서비스/기능 {scope}", scope = scope));
    out.line(&t!(
        "요청자     {who}",
        who = c.requester.as_deref().unwrap_or("-")
    ));
    out.line(&t!(
        "담당 역할   {role}",
        role = c.role.as_deref().unwrap_or("-")
    ));
    out.line(&t!(
        "노드       {node}",
        node = c.node_id.map_or_else(|| "-".to_string(), |n| n.to_string())
    ));
    out.line(&t!(
        "작업한 쪽   {who}",
        who = if c.workers.is_empty() {
            "-".to_string()
        } else {
            c.workers
                .iter()
                .map(|w| dendra_core::board::shown_label(w))
                .collect::<Vec<_>>()
                .join(", ")
        }
    ));
    if !c.reviewers.is_empty() {
        let r: Vec<String> = c.reviewers.iter().map(|n| t!("노드 {n}", n = n)).collect();
        out.line(&t!("검토 세션   {nodes}", nodes = r.join(", ")));
    }
    if !c.todo.is_empty() {
        out.line(t!("할 일:"));
        let n = c.todo.chars().count();
        let shown: String = c.todo.chars().take(TODO_CHARS).collect();
        for l in shown.lines() {
            out.line(&format!("  {}", one_line(l)));
        }
        if n > TODO_CHARS {
            out.line(&t!(
                "  (할 일이 {n}자라 앞 {shown}자만 보였다. 나머지는 위의 카드 파일에 있다.)",
                n = n,
                shown = TODO_CHARS
            ));
        }
    }
    let done = c.conditions.iter().filter(|x| x.checked).count();
    out.line(&t!(
        "완료 조건 ({done}/{all}):",
        done = done,
        all = c.conditions.len()
    ));
    for (i, x) in c.conditions.iter().enumerate() {
        out.line(&format!(
            "  {}. [{}] {}",
            i + 1,
            if x.checked { "x" } else { " " },
            x.text
        ));
    }
    if !c.proposed.is_empty() {
        out.line(t!("제안한 완료 조건(사람이 받아들이기 전):"));
        for x in &c.proposed {
            out.line(&format!("  - {x}"));
        }
    }
    if !c.notes.is_empty() {
        out.line(t!("그 밖에 적힌 글:"));
        for l in c.notes.chars().take(TODO_CHARS).collect::<String>().lines() {
            out.line(&format!("  {}", one_line(l)));
        }
        if c.notes.chars().count() > TODO_CHARS {
            out.line(t!(
                "  (길어서 앞만 보였다. 나머지는 위의 카드 파일에 있다.)"
            ));
        }
    }
    out.line(t!("기록:"));
    for l in &c.log {
        out.line(&format!("  {l}"));
    }
    for w in &c.warnings {
        out.note(&t!("dndr: 경고: {w}", w = w));
    }
}

pub fn change(change: &Change, json: bool, out: &mut dyn Output) -> Result<(), Fail> {
    if json {
        out.json(change)?;
    } else {
        for c in &change.cards {
            out.line(&card_line(c));
        }
    }
    notices(change, out);
    commit(change, out)
}

pub fn created(change: &Change, json: bool, out: &mut dyn Output) -> Result<(), Fail> {
    if json {
        out.json(change)?;
    } else {
        for c in &change.cards {
            out.line(&card_line(c));
        }
    }
    notices(change, out);
    created_commit(change, out);
    Ok(())
}

pub fn created_commit(change: &Change, out: &mut dyn Output) {
    if let Some(e) = &change.commit_error {
        out.note(&t!(
            "dndr: 경고: 카드는 만들었고, 지식 저장소의 기록(커밋)은 Dendra가 곧 다시 시도합니다. 다시 만들지 마십시오. git 오류: {e}",
            e = e
        ));
    } else if let Some(h) = &change.commit {
        out.note(&t!("커밋 {h}: {action}", h = h, action = change.action));
    }
}

pub fn notices(change: &Change, out: &mut dyn Output) {
    for n in &change.notices {
        out.note(n);
    }
}

pub fn commit(change: &Change, out: &mut dyn Output) -> Result<(), Fail> {
    if let Some(e) = &change.commit_error {
        let files: Vec<&str> = change.cards.iter().map(|c| c.file.as_str()).collect();
        return Err(Fail::Other(t!(
            "카드 파일은 바꿨지만 지식 저장소에 커밋하지 못했습니다: {e}\n\
             바뀐 파일은 그대로 있습니다: {files}. git 문제를 고친 뒤 직접 커밋하거나, \
             같은 카드를 다음에 바꿀 때 함께 커밋됩니다.",
            e = e,
            files = files.join(", ")
        )));
    }
    if let Some(h) = &change.commit {
        out.note(&t!("커밋 {h}: {action}", h = h, action = change.action));
    }
    Ok(())
}

pub fn services(services: &[ServiceRepo], out: &mut dyn Output) {
    if services.is_empty() {
        out.line(t!(
            "이어진 서비스가 없습니다. `dndr svc add <이름> <저장소 경로>`로 잇습니다."
        ));
    }
    for s in services {
        let missing = if std::path::Path::new(&s.repo).is_dir() {
            ""
        } else {
            t!("  (폴더 없음)")
        };
        out.line(&format!("{}  {}{missing}", s.name, s.repo));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 카드에_할_일이_보이고_자르면_밝힌다() {
        let show = |todo: &str| {
            let c: Card = serde_json::from_value(serde_json::json!({
                "number": 12,
                "file": "board/cards/012-결제.md",
                "title": "결제",
                "state_text": "진행",
                "workers": [],
                "conditions": [],
                "todo": todo
            }))
            .unwrap();
            let mut out = crate::cli::output::Captured::default();
            card(&c, &mut out);
            out.out
        };
        let text = show("어제 기록\n09:41 서버\u{202E} 멈춤");
        assert!(
            text.contains("할 일:\n  어제 기록\n  09:41 서버 멈춤\n"),
            "{text}"
        );
        assert!(!text.contains("만 보였다"), "{text}");
        assert!(!show("").contains("할 일"));
        let long = show(&"가나다라마 ".repeat(1000));
        assert!(
            long.contains("할 일이 6000자라 앞 4000자만 보였다"),
            "{long}"
        );
    }

    #[test]
    fn 카드_줄은_글_방향_문자와_제어_문자를_뺀다() {
        let c: Card = serde_json::from_value(serde_json::json!({
            "number": 12,
            "file": "board/cards/012-결제.md",
            "title": "결제\u{202E}21 오류\u{1b}[2J\n둘째 줄\u{2066}",
            "state_text": "진행",
            "workers": [],
            "conditions": []
        }))
        .unwrap();
        let line = card_line(&c);
        assert!(line.starts_with("012 "), "{line}");
        assert!(line.contains("결제21 오류 [2J 둘째 줄"), "{line}");
        assert!(
            !line
                .chars()
                .any(|ch| ch.is_control() || dendra_core::board::is_bidi_control(ch)),
            "{line:?}"
        );
    }
}
