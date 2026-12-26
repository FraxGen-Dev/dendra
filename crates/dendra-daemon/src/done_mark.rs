use dendra_core::board::State;
use dendra_core::personal::done;
use dendra_core::proto::{Request, Response};
use dendra_core::{t, t_in};

use crate::session::Sessions;

pub(crate) fn refused_key(node: i64) -> String {
    format!("done_refused:{node}")
}

pub(crate) fn apply(sessions: &Sessions, node: i64, answer: &str, ok: bool) -> Vec<String> {
    if !ok {
        return Vec::new();
    }
    let _ = sessions.store().set_setting(&refused_key(node), "");
    if crate::split::holds(sessions, node) {
        return Vec::new();
    }
    let Some(mark) = done::done_mark(answer) else {
        return Vec::new();
    };
    match run(sessions, node, answer, mark) {
        Ok(note) => note.into_iter().collect(),
        Err(why) => {
            let note = t!("답 끝의 done 표시를 처리하지 않았습니다: {why}", why = why);
            let again = t_in!(
                sessions.repo_lang(),
                "앞 답의 done 표시를 Dendra가 받지 않았다: {why}",
                why = why
            );
            let _ = sessions.store().set_setting(&refused_key(node), &again);
            vec![note]
        }
    }
}

fn run(
    sessions: &Sessions,
    node: i64,
    answer: &str,
    mark: Result<Vec<usize>, String>,
) -> Result<Option<String>, String> {
    if done::asks(answer) {
        return Err(t!("사람에게 묻는 답이라 체크하지도 옮기지도 않았습니다.").to_string());
    }
    let numbers = mark.map_err(|raw| {
        t!(
            "조건 번호를 읽지 못했습니다(`{raw}`). <!-- done: 1,2 --> 꼴로 적습니다.",
            raw = raw
        )
    })?;
    let (works, _) = crate::cards::roles_of(sessions, node);
    let mut cards = Vec::new();
    for (n, _) in &works {
        cards.push(crate::cards::card(sessions, *n)?);
    }
    if cards.len() > 1 {
        cards.retain(|c| c.state == Some(State::Doing));
    }
    let card = match cards.as_slice() {
        [one] => one,
        [] => return Err(t!("이 대화가 작업하는 카드를 하나로 정할 수 없습니다.").to_string()),
        _ => {
            return Err(t!(
                "이 대화가 작업하는 카드가 여럿입니다. 카드 번호를 적는 `dndr card check`로 체크하십시오."
            )
            .to_string());
        }
    };
    let number = card.number;
    let chain = sessions.chain_of(node);
    let send = |req: Request| -> Result<(), String> {
        let req = crate::in_turn::guard(&req, sessions, Some(&chain))?.unwrap_or(req);
        match crate::cards::handle_as(&req, sessions, Some(node)) {
            Response::Error { message } => Err(message),
            _ => {
                sessions.notify_change();
                Ok(())
            }
        }
    };
    let mut checked = Vec::new();
    for index in numbers {
        if index
            .checked_sub(1)
            .and_then(|i| card.conditions.get(i))
            .is_some_and(|c| c.checked)
        {
            continue;
        }
        send(Request::CardCheck {
            number,
            index,
            undo: false,
            seen: None,
            by: None,
        })?;
        checked.push(index.to_string());
    }
    let now = crate::cards::card(sessions, number)?;
    if now.state == Some(State::Review) {
        return Ok(None);
    }
    let no = format!("{number:03}");
    if !now.conditions.is_empty() && now.conditions.iter().any(|c| !c.checked) {
        return Ok((!checked.is_empty()).then(|| {
            t!(
                "카드 {no}: 완료 조건 {list}을(를) 체크했습니다. 남은 조건이 있어 검토로 옮기지 않았습니다.",
                no = no,
                list = checked.join(", ")
            )
        }));
    }
    send(Request::CardMove {
        number,
        to: State::Review.word(sessions.repo_lang()).to_string(),
        by: None,
        reason: None,
        waiting: None,
    })?;
    Ok(Some(t!(
        "카드 {no}: 완료 조건을 체크하고 검토로 옮겼습니다.",
        no = no
    )))
}

#[cfg(test)]
#[path = "done_mark_tests.rs"]
mod tests;
