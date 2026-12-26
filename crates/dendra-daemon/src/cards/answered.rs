use dendra_core::board::{Board, Card, State};
use dendra_core::worktree;
use serde_json::{Value, json};

use crate::session::Sessions;

use super::{board_lock, check_answer, left_of, open, worker_node};

pub(crate) fn view(sessions: &Sessions) -> Result<Value, String> {
    let _g = board_lock();
    let (board, _) = open(sessions)?;
    let (cards, _) = board.list()?;
    let open_state = |s| matches!(s, Some(State::Waiting | State::Doing | State::Review));
    let out: Vec<Value> = cards
        .iter()
        .filter(|c| open_state(c.state))
        .filter_map(|c| one(sessions, board.root(), c))
        .collect();
    Ok(json!({ "type": "answered", "cards": out }))
}

fn one(sessions: &Sessions, repo: &std::path::Path, card: &Card) -> Option<Value> {
    let mut nodes: Vec<i64> = card.workers.iter().filter_map(|w| worker_node(w)).collect();
    nodes.extend(card.node_id);
    nodes.retain(|n| !card.reviewers.contains(n));
    nodes.sort_unstable();
    nodes.dedup();
    let mut ids: Vec<(i64, i64)> = Vec::new();
    let mut files = false;
    {
        let st = sessions.store();
        for n in &nodes {
            let rows = st.ledger_list(Some(*n), Some(20)).ok()?.0;
            ids.extend(rows.iter().map(|r| (r.id, *n)));
        }
    }
    ids.sort_unstable_by(|a, b| b.cmp(a));
    let (ledger, node) = *ids.first()?;
    check_answer(sessions, card, node, ledger).ok()?;
    let mut answer = String::new();
    let mut send = false;
    for (id, _) in &ids {
        let e = sessions.store().ledger_entry(*id).ok().flatten()?;
        files |= e
            .files
            .iter()
            .any(|f| !f.path.replace('\\', "/").starts_with("board/"));
        send |= !e.is_error && has_send(&e.result_text);
        if *id == ledger {
            answer = e.result_text;
        }
    }
    files = files || left_of(sessions, card).map_or(true, |l| l.is_some()) || ahead(sessions, card);
    let mut why: Vec<&str> = Vec::new();
    if files {
        why.push("files");
    }
    if send {
        why.push("send");
    }
    if card.conditions.iter().any(|c| !c.checked) {
        why.push("open");
    }
    if crate::split::ever(sessions, repo, card.number) {
        why.push("split");
    }
    Some(json!({
        "number": card.number,
        "title": card.title,
        "node": node,
        "ledger": ledger,
        "answer": answer,
        "why": why,
    }))
}

fn ahead(sessions: &Sessions, card: &Card) -> bool {
    let Some(node) = card.node_id else {
        return false;
    };
    let Ok(Some(rec)) = sessions.store().worktree(node) else {
        return false;
    };
    let Ok(Some(service)) = sessions.store().service(&rec.service) else {
        return true;
    };
    worktree::not_in_base(std::path::Path::new(&service.repo), &rec.branch, &rec.base)
        .is_none_or(|n| n > 0)
}

pub(crate) fn superseded(sessions: &Sessions) -> Result<Value, String> {
    let _g = board_lock();
    let (board, _) = open(sessions)?;
    let (cards, _) = board.list()?;
    let open_card = |c: &Card| c.state.is_some_and(|s| !s.is_closed());
    let mut out: Vec<Value> = Vec::new();
    let oldest = cards
        .iter()
        .filter(|c| open_card(c))
        .map(|c| c.number)
        .min();
    for new in cards
        .iter()
        .filter(|c| oldest.is_some_and(|n| c.number > n) && c.state != Some(State::Cancelled))
    {
        let named = board.get(new.number).ok().and_then(|c| earlier(&c.todo));
        let mut olds = cards
            .iter()
            .filter(|o| open_card(o) && follows(new, named, o));
        let (Some(old), None) = (olds.next(), olds.next()) else {
            continue;
        };
        let busy = old
            .node_id
            .iter()
            .copied()
            .chain(old.workers.iter().filter_map(|w| worker_node(w)))
            .any(|n| sessions.is_running(n));
        let kept = sessions
            .store()
            .setting(&keep_key(board.root(), old.number, new.number));
        if busy
            || !matches!(kept, Ok(None))
            || crate::split::ever(sessions, board.root(), old.number)
        {
            continue;
        }
        out.push(json!({ "old": old.number, "old_title": old.title, "new": new.number, "new_title": new.title }));
    }
    Ok(json!({ "type": "superseded", "pairs": out }))
}

fn follows(new: &Card, named: Option<u32>, old: &Card) -> bool {
    old.number < new.number
        && (named == Some(old.number) || followed(&new.title).is_some_and(|t| t == old.title))
}

pub(super) fn carried_on(board: &Board, card: &Card) -> bool {
    board.list().is_ok_and(|(cards, _)| {
        cards
            .iter()
            .filter(|c| c.number > card.number && c.state != Some(State::Cancelled))
            .any(|c| {
                let named = board.get(c.number).ok().and_then(|c| earlier(&c.todo));
                follows(c, named, card)
            })
    })
}

pub(crate) fn keep(sessions: &Sessions, old: u32, new: u32) -> Result<(), String> {
    let (board, _) = open(sessions)?;
    sessions
        .store()
        .set_setting(&keep_key(board.root(), old, new), "1")
}

fn keep_key(repo: &std::path::Path, old: u32, new: u32) -> String {
    format!("superseded_keep:{}:{old}:{new}", repo.display())
}

fn followed(title: &str) -> Option<&str> {
    title
        .strip_suffix(" 이어서")
        .or_else(|| title.strip_suffix(" (continued)"))
}

fn earlier(todo: &str) -> Option<u32> {
    todo.lines().find_map(|l| {
        let l = l.trim();
        let rest = l
            .strip_prefix("앞 카드:")
            .or_else(|| l.strip_prefix("Earlier card:"))?;
        rest.split_whitespace().next()?.parse().ok()
    })
}

fn has_send(answer: &str) -> bool {
    answer.lines().any(|l| {
        let l = l.trim_start();
        (l.starts_with("```") || l.starts_with("~~~"))
            && l.trim_start_matches(['`', '~']).trim() == "send"
    })
}

#[cfg(test)]
mod tests {
    use super::{earlier, followed, has_send};

    #[test]
    fn only_the_two_sure_marks_name_an_earlier_card() {
        assert_eq!(followed("휴강 문자 이어서"), Some("휴강 문자"));
        assert_eq!(followed("Notice (continued)"), Some("Notice"));
        assert_eq!(followed("이어서 쓰기"), None);
        assert_eq!(earlier("앞 카드: 012 휴강 문자\n다시"), Some(12));
        assert_eq!(earlier("012번 카드를 참고"), None);
    }

    #[test]
    fn send_block_is_seen_only_as_a_fence() {
        assert!(has_send("안녕\n```send\n홍길동님께\n```"));
        assert!(has_send("  ~~~~ send\n글\n~~~~"));
        assert!(!has_send("```text\nsend\n```"));
        assert!(!has_send("send 라는 말만 있다"));
    }
}
