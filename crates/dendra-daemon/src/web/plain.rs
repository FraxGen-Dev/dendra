use dendra_core::board::{Card, Change};
use dendra_core::lang::Lang;
use dendra_core::proto::Response;

mod hide;
mod inner;

pub(super) fn names(repo: Option<&std::path::Path>, s: &mut String) {
    let l = if english(s) { Lang::En } else { Lang::Ko };
    let t = dendra_core::personal::names::said(l, repo, s);
    *s = t;
}

fn no_commands(s: &mut String) {
    let has = |t: &str| t.contains("`git ") || t.contains("`gh ");
    if !has(s) {
        return;
    }
    let mut parts = vec![String::new()];
    let mut code = false;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        code ^= c == '`';
        if let Some(p) = parts.last_mut() {
            p.push(c);
        }
        if !code && (c == '\n' || (c == '.' && chars.peek() == Some(&' '))) {
            parts.push(String::new());
        }
    }
    let kept: String = parts
        .iter()
        .filter(|p| !has(p))
        .map(String::as_str)
        .collect();
    let tell = dendra_core::t!("코드를 맡은 사람에게 이 알림을 전해 주십시오.");
    *s = format!("{} {tell}", kept.trim_end())
        .trim_start()
        .to_string();
}

fn no_run(s: &mut String) {
    for l in dendra_core::lang::ALL {
        let text = |ko| dendra_core::lang::text(l, ko);
        let Some(at) = s.find(text(dendra_core::law::NO_LOW)) else {
            continue;
        };
        let outside = text(dendra_core::ko!(
            "작업 폴더가 Dendra가 만든 카드 worktree(<데이터 폴더>\\worktrees\\<서비스>\\<카드>)가 아님: {path}"
        ));
        let no_service = [
            outside.split("{path}").next().unwrap_or(outside),
            text(dendra_core::ko!("아직 세션이 없어 작업 폴더를 모름")),
        ]
        .iter()
        .any(|w| s[at..].contains(w));
        let say = if no_service {
            dendra_core::t!(
                "이 일은 명령 실행 없이 합니다. 명령이 필요하면 새 일을 만들 때 서비스를 고르십시오."
            )
        } else {
            dendra_core::t!(
                "이 일은 명령 실행 없이 합니다. 명령이 필요하면 코드를 맡은 사람에게 알려 주십시오."
            )
        };
        s.replace_range(at.., say);
        return;
    }
}

fn no_folders(s: &mut String) {
    let mut out = String::with_capacity(s.len());
    let mut rest = s.as_str();
    loop {
        let found = rest.char_indices().find(|&(i, c)| {
            let b = &rest.as_bytes()[i..];
            let before = rest[..i].chars().last();
            c.is_ascii_alphabetic()
                && b.len() > 2
                && b[1] == b':'
                && (b[2] == b'\\' || b[2] == b'/')
                && !before.is_some_and(|p| p.is_ascii_alphanumeric())
        });
        let Some((start, _)) = found else {
            out.push_str(rest);
            break;
        };
        let body = &rest[start + 2..];
        let mut open = 0usize;
        let mut end = body.len();
        for (i, c) in body.char_indices() {
            let stop = match c {
                '(' => {
                    open += 1;
                    false
                }
                ')' if open > 0 => {
                    open -= 1;
                    false
                }
                ')' | ':' | '"' | '`' | '\n' | '」' | '”' | '|' | '<' | '>' => true,
                '.' => body.len() == i + 1 || body[i + 1..].starts_with(' '),
                ',' => body[i + 1..].starts_with(' '),
                _ => false,
            };
            if stop {
                end = i;
                break;
            }
        }
        let head = rest[..start]
            .strip_suffix("\\\\?\\")
            .unwrap_or(&rest[..start]);
        out.push_str(head);
        let path = body[..end].trim_end_matches(['\\', '/', ' ']);
        out.push_str(path.rsplit(['\\', '/']).next().unwrap_or(path));
        rest = &body[end..];
    }
    *s = out;
}

pub(super) fn notice_words(s: &mut String) {
    no_run(s);
    if let Some(n) = crate::hr::web_stale(s) {
        *s = n;
    }
    no_commands(s);
    no_folders(s);
}

fn name_places(resp: &mut Response, repo: Option<&std::path::Path>) {
    let all = |v: &mut Vec<String>| {
        for s in v {
            notice_words(s);
            names(repo, s);
        }
    };
    match resp {
        Response::Error { message } => {
            no_commands(message);
            names(repo, message);
        }
        Response::Pong { notices, .. }
        | Response::Services { notices, .. }
        | Response::Schedules { notices, .. }
        | Response::Started { notices, .. }
        | Response::Delegated { notices, .. } => all(notices),
        Response::Turn { report } => all(&mut report.notices),
        Response::CardChange { change } => all(&mut change.notices),
        Response::CardSession { change, .. } => all(&mut change.notices),
        Response::Personal { view } => {
            all(&mut view.notes);
            all(&mut view.done);
        }
        Response::Curator { view } => {
            for i in &mut view.items {
                names(repo, &mut i.what);
                names(repo, &mut i.why);
                if let Some(a) = i.ask.as_mut() {
                    names(repo, a);
                }
            }
            all(&mut view.notices);
            if let Some(n) = view.no_ask_note.as_mut() {
                names(repo, n);
            }
        }
        _ => {}
    }
}

pub fn response(resp: &mut Response) {
    response_in(resp, None);
}

pub fn response_in(resp: &mut Response, repo: Option<&std::path::Path>) {
    name_places(resp, repo);
    match resp {
        Response::Card { card } => self::card(card),
        Response::Cards { cards, .. } => cards.iter_mut().for_each(worker_nodes),
        Response::CardChange { change } => self::change(change),
        Response::CardSession { change, .. } => self::change(change),
        Response::Roles {
            roles, node, gaps, ..
        } => {
            for v in roles.iter_mut().chain(node.as_deref_mut()) {
                if let Some(w) = v.os_wall.as_mut() {
                    notice_words(w);
                    *w = worktree_words(w);
                }
                for g in &mut v.claude_gaps {
                    *g = worktree_words(g);
                }
            }
            for g in gaps {
                *g = worktree_words(g);
            }
        }
        Response::Personal { view } => {
            view.notes.retain(|n| {
                !n.contains("(카드 0") && !n.contains("(card 0") && !n.contains("(Card 0")
            });
            for d in &mut view.done {
                *d = personal_done(d);
            }
            if let Some(d) = view.detail.as_mut() {
                d.text = mask_mcp_values(&d.text);
            }
        }
        Response::Curator { view } => {
            for i in &mut view.items {
                i.by = curator_by(&i.by);
                i.why = curator_why(&i.why);
            }
        }
        _ => {}
    }
}

fn curator_by(by: &str) -> String {
    let agent = |s: &str, head: &str, tail: &str| {
        s.strip_prefix(head)
            .and_then(|r| r.strip_suffix(tail))
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    };
    if by == "큐레이터" {
        "폴폴".into()
    } else if by == "Curator" {
        "Dusty".into()
    } else if let Some(r) = by.strip_prefix("큐레이터(대장 ") {
        format!("폴폴(대장 {r}")
    } else if let Some(r) = by.strip_prefix("Curator (ledger ") {
        format!("Dusty (ledger {r}")
    } else if agent(by, "노드 ", "의 에이전트") {
        "대화의 에이전트".into()
    } else if agent(by, "agent of node ", "") {
        "Chat agent".into()
    } else {
        by.to_string()
    }
}

fn curator_why(why: &str) -> String {
    let s = agent_mark(why, "의 에이전트이(가) ", |_| "에이전트가 ".into());
    let s = agent_mark(&s, "의 에이전트", |_| "에이전트".into());
    let s = drop_node_paren(&s, "(노드 ", "");
    let s = drop_node_paren(&s, "(node ", " ");
    let mut out = String::new();
    let mut rest = s.as_str();
    let key = "agent of node ";
    while let Some(i) = rest.find(key) {
        let after = &rest[i + key.len()..];
        let digits = after.chars().take_while(char::is_ascii_digit).count();
        out.push_str(&rest[..i]);
        if digits > 0 {
            out.push_str("the agent");
            rest = &after[digits..];
        } else {
            out.push_str(key);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

fn drop_node_paren(s: &str, head: &str, space: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find(head) {
        let after = &rest[i + head.len()..];
        let digits = after.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 && after[digits..].starts_with(')') {
            out.push_str(rest[..i].strip_suffix(space).unwrap_or(&rest[..i]));
            rest = &after[digits + 1..];
        } else {
            out.push_str(&rest[..i + head.len()]);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

fn personal_done(d: &str) -> String {
    match (d.find("회사 승인자("), d.find("세션에 실리지 않는다.")) {
        (Some(a), Some(b)) if a < b => {
            format!("{}승인 기다림에서 수락할 때까지 {}", &d[..a], &d[b..])
        }
        _ => personal_done_en(d),
    }
}

fn personal_done_en(d: &str) -> String {
    let Some(at) = d.find("`dndr personal approve") else {
        return d.to_string();
    };
    let start = d[..at].rfind(". ").map_or(0, |i| i + 2);
    let Some(close) = d[at + 1..].find('`').map(|i| at + 1 + i) else {
        return d.to_string();
    };
    let end = d[close..]
        .find(". ")
        .map(|i| close + i + 2)
        .or_else(|| d[close..].rfind('.').map(|i| close + i + 1))
        .unwrap_or(d.len());
    format!(
        "{}It is not loaded into sessions until accepted in Waiting for approval.{}{}",
        &d[..start],
        if end < d.len() { " " } else { "" },
        d[end..].trim_start()
    )
}

fn mask_mcp_values(text: &str) -> String {
    fn walk(v: &mut serde_json::Value) -> bool {
        let mut hit = false;
        match v {
            serde_json::Value::Object(m) => {
                for (k, x) in m.iter_mut() {
                    if matches!(k.as_str(), "env" | "headers")
                        && let serde_json::Value::Object(inner) = x
                    {
                        for val in inner.values_mut() {
                            *val = serde_json::Value::String("••••".into());
                        }
                        hit = true;
                        continue;
                    }
                    hit |= walk(x);
                }
            }
            serde_json::Value::Array(a) => {
                for x in a {
                    hit |= walk(x);
                }
            }
            _ => {}
        }
        hit
    }
    let Ok(mut v) = serde_json::from_str::<serde_json::Value>(text) else {
        return text.to_string();
    };
    if !walk(&mut v) {
        return text.to_string();
    }
    serde_json::to_string_pretty(&v).unwrap_or_else(|_| text.to_string())
}

fn worktree_words(s: &str) -> String {
    let table: &[(&str, &str)] = if english(s) {
        &[
            ("a card worktree", "a card's working copy"),
            ("card worktree", "card's working copy"),
            ("Worktree", "Working copy"),
            ("worktree", "working copy"),
        ]
    } else {
        &[
            ("카드 worktree", "카드 작업 사본"),
            ("worktree를", "작업 사본을"),
            ("worktree는", "작업 사본은"),
            ("worktree가", "작업 사본이"),
            ("worktree", "작업 사본"),
        ]
    };
    table
        .iter()
        .fold(s.to_string(), |t, (from, to)| word(&t, from, to))
}

pub fn change(c: &mut Change) {
    c.action = if let Some(a) = inner::action(&c.action) {
        a
    } else if english(&c.action) {
        line_en(&action_en(&c.action))
    } else {
        line(&action(&c.action))
    };
    for n in &mut c.notices {
        *n = notice(n);
    }
    for card in &mut c.cards {
        self::card(card);
    }
}

fn notice(n: &str) -> String {
    let mut t = line(n);
    for (from, to) in [
        ("작업 사본은 남겨 두었다.", "작업 사본은 남겨 두었습니다."),
        (
            "아직 원본 폴더에 들어가지 않은 바뀜이 있다.",
            "아직 원본 폴더에 들어가지 않은 바뀜이 있습니다.",
        ),
        (
            "끝낸 카드는 \"회사 자료에 넣기\"로 넣는다.",
            "끝낸 카드는 \"회사 자료에 넣기\"로 넣을 수 있습니다.",
        ),
        (
            "에이전트가 아직 이 작업 사본에서 일하는 중이다.",
            "에이전트가 아직 이 작업 사본에서 일하는 중입니다.",
        ),
        (
            "아직 저장하지 않은 바뀜이 있다.",
            "아직 저장하지 않은 바뀜이 있습니다.",
        ),
        ("작업 사본을 지웠다.", "작업 사본을 지웠습니다."),
    ] {
        t = t.replace(from, to);
    }
    t
}

fn worker_nodes(c: &mut Card) {
    c.worker_nodes = (c.workers.iter())
        .filter_map(|w| crate::cards::worker_node(w))
        .collect();
}

pub fn card(c: &mut Card) {
    let own = c.node_id;
    worker_nodes(c);
    for w in &mut c.workers {
        *w = worker(w, own);
    }
    let reviewers = c.reviewers.clone();
    for l in &mut c.log {
        *l = inner::chats(&line(l), own, &reviewers);
    }
    c.log_short = c.log.iter().map(|l| inner::short(l)).collect();
    if c.log_short.iter().all(Option::is_none) {
        c.log_short.clear();
    }
}

fn english(s: &str) -> bool {
    !s.split_whitespace()
        .filter(|w| !w.contains(['\\', '/']))
        .any(|w| w.chars().any(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c)))
}

fn action(s: &str) -> String {
    let mut t = agent_mark(s, "의 에이전트)", |_| "에이전트가 직접)".into());
    if let Some(i) = t.find("검토 세션 노드 ")
        && t[i + "검토 세션 노드 ".len()..]
            .chars()
            .all(|c| c.is_ascii_digit())
    {
        t = format!("{}검토 대화 열기", &t[..i]);
    }
    for (tail, to) in [
        (" 세션 연결", "에이전트 대화 열기"),
        (" 연결", "에이전트 대화 자리 붙이기"),
    ] {
        if let Some(head) = t.strip_suffix(tail)
            && let Some(i) = head.rfind("노드 ")
            && head[i + "노드 ".len()..]
                .chars()
                .all(|c| c.is_ascii_digit())
            && head.len() > i + "노드 ".len()
        {
            t = format!("{}{to}", &head[..i]);
            break;
        }
    }
    t
}

fn action_en(s: &str) -> String {
    agent_mark_en(s)
}

fn worker(w: &str, own: Option<i64>) -> String {
    let en = dendra_core::lang::ui() == dendra_core::lang::Lang::En;
    match node_number(w.trim()) {
        Some((n, _)) if Some(n) == own && !en => "에이전트(이 카드의 대화)".into(),
        Some((n, _)) if !en => format!("에이전트(대화 {n})"),
        Some((n, _)) if Some(n) == own => "Agent (this card's chat)".into(),
        Some((n, _)) => format!("Agent (chat {n})"),
        None => w.to_string(),
    }
}

fn node_number(w: &str) -> Option<(i64, bool)> {
    if let Some(n) = w.strip_prefix("노드 ") {
        return n.parse().ok().map(|n| (n, false));
    }
    let n = w
        .strip_prefix("node ")
        .or_else(|| w.strip_prefix("Node "))?;
    n.parse().ok().map(|n| (n, true))
}

pub fn line(s: &str) -> String {
    if let Some(at) = inner::note_body(s) {
        let (head, body) = s.split_at(at);
        let mut out = plain_line(&inner::line(head));
        if head.ends_with(' ') && !out.ends_with(' ') {
            out.push(' ');
        }
        out.push_str(&body.replace('`', ""));
        return out;
    }
    plain_line(s)
}

fn plain_line(s: &str) -> String {
    let s = &inner::line(&hide::line(&drop_commands(s)));
    if english(s) {
        let mut t = line_en(s);
        names(None, &mut t);
        return t;
    }
    let mut t = s.to_string();
    t = sentence(
        &t,
        "worktree를 만들었다: ",
        &[". 브랜치 ", ")."],
        |v| {
            format!(
                "이 카드의 작업 사본을 만들었다(원본은 그대로 둔다): {}.",
                v[0]
            )
        },
    );
    t = sentence(
        &t,
        "worktree 폴더가 없어(손으로 지운 것으로 본다) 브랜치 ",
        &[
            "에서 다시 만들었다: ",
            ". 브랜치에 커밋한 것은 남아 있고, 커밋하지 않았던 변경은 폴더와 함께 없어졌다.",
        ],
        |v| {
            format!(
                "작업 사본 폴더가 없어 다시 만들었다: {}. 저장해 둔 것은 남아 있고, 저장하지 않았던 변경은 없어졌다.",
                v[1]
            )
        },
    );
    t = sentence(
        &t,
        "카드 세션 노드 ",
        &["을(를) 열었다. 작업한 쪽에 적었다."],
        |_| "에이전트 대화를 열었다. 작업자로 적었다.".into(),
    );
    t = sentence(&t, "카드 노드 ", &["을(를) 이었다."], |_| {
        "에이전트 대화 자리를 붙였다.".into()
    });
    if let Some(i) = t.find("검토 세션 노드 ")
        && t[i..].contains("을(를) 열었다. 작업 세션을 fork하지 않은 새 세션이다.")
    {
        t = format!(
            "{}검토 대화를 열었다. 작업 대화와 따로 새로 시작했다.",
            &t[..i]
        );
    }
    t = agent_mark(&t, "의 에이전트가 턴 안에서 했다.", |n| {
        format!("에이전트(대화 {n})가 했다.")
    });
    for (from, to) in [
        ("작업한 쪽", "작업자"),
        ("옮긴 쪽", "옮긴 이"),
        ("worktree를", "작업 사본을"),
        ("worktree는", "작업 사본은"),
        ("worktree가", "작업 사본이"),
        ("worktree", "작업 사본"),
        ("부모 브랜치", "원본 갈래"),
        ("브랜치", "작업 갈래"),
        ("커밋", "기록"),
        ("턴이 진행 중이다", "에이전트가 일하는 중이다"),
        ("턴이 끝난 뒤", "에이전트 일이 끝난 뒤"),
    ] {
        t = word(&t, from, to);
    }
    let mut t = nodes(&t);
    names(None, &mut t);
    t
}

fn drop_commands(s: &str) -> String {
    let mut t = s.to_string();
    while let Some(at) = t.find("`dndr ") {
        let Some(close) = t[at + 1..].find('`').map(|i| at + 1 + i) else {
            break;
        };
        match t[..at].rfind(". ") {
            Some(i) => {
                let end = t[close..].find(". ").map_or(t.len(), |j| close + j + 2);
                t.replace_range(i + 2..end, "");
            }
            None => {
                t.replace_range(at..=close, "");
                if t[at..].starts_with(' ') && t[..at].ends_with(' ') {
                    t.remove(at);
                }
            }
        }
    }
    let kept = t.trim_end().len();
    t.truncate(kept);
    t
}

fn line_en(s: &str) -> String {
    let mut t = agent_mark_en(s);
    for (from, to) in [
        ("Worktree", "Working copy"),
        ("worktree", "working copy"),
        ("parent branch", "original track"),
        ("Branch", "Work track"),
        ("branch", "work track"),
        ("uncommitted", "unsaved"),
        ("committed", "saved"),
        ("Commits", "Saves"),
        ("commits", "saves"),
        ("Commit", "Save"),
        ("commit", "save"),
        ("the turn is running", "the agent is working"),
        ("after the turn ends", "after the agent finishes"),
    ] {
        t = word(&t, from, to);
    }
    nodes_en(&t)
}

fn agent_of_en(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    let key = "agent of node ";
    while let Some(i) = rest.find(key) {
        let after = &rest[i + key.len()..];
        let digits = after.chars().take_while(char::is_ascii_digit).count();
        out.push_str(&rest[..i]);
        if digits > 0 {
            out.push_str(&format!("node {}'s agent", &after[..digits]));
            rest = &after[digits..];
        } else {
            out.push_str(key);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

fn agent_mark_en(s: &str) -> String {
    let s = &agent_of_en(s);
    let mut out = String::new();
    let mut rest = s.as_str();
    let tail = "'s agent";
    while let Some(i) = rest.find(tail) {
        let head = &rest[..i];
        let digits = head.chars().rev().take_while(char::is_ascii_digit).count();
        let num_at = head.len() - digits;
        let before = head[..num_at]
            .strip_suffix("node ")
            .or_else(|| head[..num_at].strip_suffix("Node "));
        match before {
            Some(b) if digits > 0 => {
                let after = &rest[i + tail.len()..];
                if b.ends_with('(') && after.starts_with(')') {
                    out.push_str(b);
                    out.push_str("by the agent");
                } else {
                    let (b, the) = match b.strip_suffix("the ").or_else(|| b.strip_suffix("The ")) {
                        Some(x) => (x, &b[x.len()..x.len() + 3]),
                        None => (b, "the"),
                    };
                    out.push_str(b);
                    out.push_str(&format!("{the} agent (chat {})", &head[num_at..]));
                }
            }
            _ => {
                out.push_str(head);
                out.push_str(tail);
            }
        }
        rest = &rest[i + tail.len()..];
    }
    out.push_str(rest);
    out
}

fn nodes_en(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    loop {
        let found = ["node ", "Node "]
            .iter()
            .filter_map(|k| rest.find(k).map(|i| (i, *k)))
            .min();
        let Some((i, key)) = found else { break };
        let before = rest[..i].chars().last().or_else(|| out.chars().last());
        out.push_str(&rest[..i]);
        let after = &rest[i + key.len()..];
        let digits = after.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 && !before.is_some_and(|c| c.is_ascii_alphanumeric()) {
            out.push_str(if key == "Node " {
                "Agent chat "
            } else {
                "agent chat "
            });
            out.push_str(&after[..digits]);
            rest = &after[digits..];
        } else {
            out.push_str(key);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

fn word(s: &str, from: &str, to: &str) -> String {
    let edge =
        |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '\\' || c == '/');
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find(from) {
        let before = rest[..i].chars().last().or_else(|| out.chars().last());
        let after = rest[i + from.len()..].chars().next();
        out.push_str(&rest[..i]);
        if edge(before) || edge(after) {
            out.push_str(from);
        } else {
            out.push_str(to);
        }
        rest = &rest[i + from.len()..];
    }
    out.push_str(rest);
    out
}

fn sentence(s: &str, head: &str, seps: &[&str], f: impl Fn(&[&str]) -> String) -> String {
    let Some(start) = s.find(head) else {
        return s.to_string();
    };
    let mut at = start + head.len();
    let mut vals = Vec::new();
    for sep in seps {
        let Some(i) = s[at..].find(sep) else {
            return s.to_string();
        };
        vals.push(&s[at..at + i]);
        at += i + sep.len();
    }
    format!("{}{}{}", &s[..start], f(&vals), &s[at..])
}

fn agent_mark(s: &str, tail: &str, f: impl Fn(&str) -> String) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find(tail) {
        let head = &rest[..i];
        let digits = head.chars().rev().take_while(char::is_ascii_digit).count();
        let num_at = head.len() - digits;
        match head[..num_at].strip_suffix("노드 ") {
            Some(before) if digits > 0 => {
                out.push_str(before);
                out.push_str(&f(&head[num_at..]));
            }
            _ => {
                out.push_str(head);
                out.push_str(tail);
            }
        }
        rest = &rest[i + tail.len()..];
    }
    out.push_str(rest);
    out
}

fn nodes(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("노드 ") {
        out.push_str(&rest[..i]);
        let after = &rest[i + "노드 ".len()..];
        let digits = after.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 {
            out.push_str("에이전트 대화 ");
            out.push_str(&after[..digits]);
            rest = &after[digits..];
        } else {
            out.push_str("노드 ");
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 큐레이터_칸에_노드와_고르지_않은_조사가_보이지_않는다() {
        assert_eq!(curator_by("노드 1의 에이전트"), "대화의 에이전트");
        assert_eq!(curator_by("agent of node 12"), "Chat agent");
        assert_eq!(curator_by("이수진"), "이수진");
        assert_eq!(curator_by("큐레이터(대장 3)"), "폴폴(대장 3)");
        assert_eq!(curator_by("Curator (ledger 3)"), "Dusty (ledger 3)");
        assert_eq!(curator_by("노드 장의 에이전트"), "노드 장의 에이전트");
        for (old, new) in [
            (
                "노드 1의 에이전트이(가) 대화(노드 1)에서 들은 규칙",
                "에이전트가 대화에서 들은 규칙",
            ),
            (
                "노드 7의 에이전트이(가) 대화에서 들은 허락",
                "에이전트가 대화에서 들은 허락",
            ),
            (
                "Rule agent of node 7 heard in a chat (node 7)",
                "Rule the agent heard in a chat",
            ),
            (
                "Permission agent of node 7 heard in a conversation",
                "Permission the agent heard in a conversation",
            ),
            (
                "카드 003의 대화에서 에이전트가 들은 규칙",
                "카드 003의 대화에서 에이전트가 들은 규칙",
            ),
            ("이수진 님이 직접 올림", "이수진 님이 직접 올림"),
            ("(노드 a) 그대로", "(노드 a) 그대로"),
        ] {
            let got = curator_why(old);
            assert_eq!(got, new);
            assert!(!got.contains("노드") || old.contains("노드 a"), "{got}");
            assert!(!got.contains("이(가)"), "{got}");
        }
    }

    #[test]
    fn 화면의_mcp_설정은_env와_headers_값을_이름과_상관없이_가린다() {
        let text = r#"{
  "command": "wiki.exe",
  "args": ["--port", "8080"],
  "env": { "LOG_LEVEL": "debug", "API_TOKEN": "****" },
  "headers": { "X-Wiki-Session": "abc-123" },
  "servers": [{ "env": { "PLAIN": "visible-value" } }]
}"#;
        let out = mask_mcp_values(text);
        for gone in ["debug", "abc-123", "visible-value"] {
            assert!(!out.contains(gone), "{out}");
        }
        for kept in [
            "LOG_LEVEL",
            "API_TOKEN",
            "X-Wiki-Session",
            "PLAIN",
            "wiki.exe",
            "8080",
        ] {
            assert!(out.contains(kept), "{out}");
        }
        assert!(out.contains("••••"), "{out}");
        assert_eq!(mask_mcp_values("# 말투\n- 짧게"), "# 말투\n- 짧게");
        assert_eq!(mask_mcp_values(r#"{"command":"a"}"#), r#"{"command":"a"}"#);
        let mut r = Response::Personal {
            view: Box::new(dendra_core::personal::View {
                detail: Some(dendra_core::personal::Detail {
                    key: "g1".into(),
                    title: "사내 위키".into(),
                    source: "~/.claude.json".into(),
                    text: text.into(),
                }),
                ..Default::default()
            }),
        };
        response(&mut r);
        let Response::Personal { view } = r else {
            unreachable!()
        };
        assert!(!view.detail.unwrap().text.contains("abc-123"));
    }

    #[test]
    fn 개인_설정의_승인_대기_글은_명령_대신_승인_기다림을_가리킨다() {
        let d = "옮김(승인 대기 2번) MCP 사내 위키 (stdio). 회사 승인자(company/rules/approvals.md)가 \
                 `dndr personal approve 2 --by <이름>`으로 정할 때까지 세션에 실리지 않는다.";
        assert_eq!(
            personal_done(d),
            "옮김(승인 대기 2번) MCP 사내 위키 (stdio). 승인 기다림에서 수락할 때까지 세션에 실리지 않는다."
        );
        assert_eq!(personal_done("옮김 규칙 말투"), "옮김 규칙 말투");
    }

    #[test]
    fn 카드_기록의_개발_말을_회사_말로_바꾼다() {
        let cases = [
            (
                r"- 2026-12-14: 상태 대기 → 진행. 카드 노드 3을(를) 이었다. worktree를 만들었다: C:\데이터 폴더\worktrees\주문 앱\002. 브랜치 dendra/002(부모 main).",
                "- 2026-12-14: 상태 대기 → 진행. 에이전트 대화 자리를 붙였다. 이 카드의 작업 사본을 만들었다(원본은 그대로 둔다).",
            ),
            (
                "- 2026-12-14: 카드 세션 노드 3을(를) 열었다. 작업한 쪽에 적었다.",
                "- 2026-12-14: 에이전트 대화를 열었다. 작업자로 적었다.",
            ),
            (
                "- 2026-12-14: 상태 검토 → 완료. 확인: 박 대표(작업한 쪽 노드 1).",
                "- 2026-12-14: 상태 검토 → 완료. 박 대표가 확인했다(에이전트 대화 1의 작업).",
            ),
            (
                "- 2026-12-14: 상태 진행 → 검토. 작업한 쪽 노드 12.",
                "- 2026-12-14: 상태 진행 → 검토. 작업자 에이전트 대화 12.",
            ),
            (
                r"worktree 폴더가 없어(손으로 지운 것으로 본다) 브랜치 dendra/002에서 다시 만들었다: D:\사본 (1)\002. 브랜치에 커밋한 것은 남아 있고, 커밋하지 않았던 변경은 폴더와 함께 없어졌다.",
                "작업 사본 폴더가 없어 다시 만들었다. 저장해 둔 것은 남아 있고, 저장하지 않았던 변경은 없어졌다.",
            ),
            (
                "worktree를 지우지 않고 남겼다: C:\\w\\002. 이 worktree에서 턴이 진행 중이다.",
                "작업 사본은 남겨 두었다. 에이전트가 아직 이 작업 사본에서 일하는 중이다.",
            ),
            ("노드 트리 그림을 고친다", "노드 트리 그림을 고친다"),
            ("만들었다. 요청자 박 대표.", "만들었다. 요청자 박 대표."),
            (
                r"worktree를 지웠다: C:\데이터\worktrees\002.",
                "작업 사본을 지웠다.",
            ),
        ];
        for (from, to) in cases {
            assert_eq!(line(from), to, "{from}");
        }
    }

    #[test]
    fn 했습니다_글의_노드_연결을_바꾼다() {
        assert_eq!(
            action("카드 001: 노드 3 세션 연결"),
            "카드 001: 에이전트 대화 열기"
        );
        assert_eq!(
            action("카드 001: 노드 12 연결"),
            "카드 001: 에이전트 대화 자리 붙이기"
        );
        assert_eq!(action("카드 001: 대기 → 진행"), "카드 001: 대기 → 진행");
        assert_eq!(
            line(&action("카드 002: worktree 정리")),
            "카드 002: 작업 사본 정리"
        );
    }

    #[test]
    fn 작업자는_이_카드의_대화와_다른_대화와_사람을_가른다() {
        use dendra_core::lang::{Lang, with};
        with(Lang::Ko, || {
            assert_eq!(worker("노드 7", Some(7)), "에이전트(이 카드의 대화)");
            assert_eq!(worker("노드 2", Some(7)), "에이전트(대화 2)");
            assert_eq!(worker("박 대표", Some(7)), "박 대표");
            assert_eq!(worker("node 7", Some(7)), "에이전트(이 카드의 대화)");
        });
        with(Lang::En, || {
            assert_eq!(worker("노드 7", Some(7)), "Agent (this card's chat)");
            assert_eq!(worker("노드 2", Some(7)), "Agent (chat 2)");
        });
    }

    #[test]
    fn 영어_기록의_개발_말을_영어_회사_말로_바꾼다() {
        let cases = [
            (
                r"- 2026-12-14: Status waiting → doing. Created worktree: C:\data dir\worktrees\app\002. Branch dendra/002 (parent main).",
                "- 2026-12-14: Status waiting → doing. Created a working copy for this card (the original stays as it is).",
            ),
            (
                "- 2026-12-14: Status review → done. Checked by: Kim (worked by node 1).",
                "- 2026-12-14: Status review → done. Checked by: Kim (worked by agent chat 1).",
            ),
            (
                "Commits on the branch remain; uncommitted changes were lost.",
                "Saves on the work track remain; unsaved changes were lost.",
            ),
            (
                "- 2026-12-14: Condition 1 checked. node 5's agent did this in a turn.",
                "- 2026-12-14: Condition 1 checked. the agent (chat 5) did this in a turn.",
            ),
            ("Fix the node tree", "Fix the node tree"),
            ("subnode 3 and unbranched", "subnode 3 and unbranched"),
            (
                r"Removed worktree: C:\데이터\worktrees\002.",
                r"Removed working copy: C:\데이터\worktrees\002.",
            ),
        ];
        for (from, to) in cases {
            assert_eq!(line(from), to, "{from}");
        }
        assert_eq!(
            action_en("card 003: condition 1 checked (node 5's agent)"),
            "card 003: condition 1 checked (by the agent)"
        );
        assert_eq!(
            action_en("Card 003: Note (agent of node 5): ok"),
            "Card 003: Note (by the agent): ok"
        );
        assert_eq!(
            agent_mark_en("asked by agent of node 12"),
            "asked by the agent (chat 12)"
        );
        dendra_core::lang::with(dendra_core::lang::Lang::En, || {
            assert_eq!(worker("node 7", Some(7)), "Agent (this card's chat)");
            assert_eq!(worker("node 2", Some(7)), "Agent (chat 2)");
        });
        assert_eq!(
            agent_mark_en("Done by the agent of node 1 within its turn."),
            "Done by the agent (chat 1) within its turn."
        );
        assert_eq!(worker("Kim", Some(7)), "Kim");
        assert_eq!(
            line(" Done by the agent of node 3 within its turn."),
            " Done by the agent (chat 3)."
        );
        assert_eq!(
            line("worktree를 지웠다: C:\\w\\002."),
            "작업 사본을 지웠다."
        );
        let d = "Copied (pending approval #2) MCP wiki (stdio). It is not loaded into sessions until the company approver decides with `dndr personal approve 2 --by <name>`. Done.";
        assert_eq!(
            personal_done(d),
            "Copied (pending approval #2) MCP wiki (stdio). It is not loaded into sessions until accepted in Waiting for approval. Done."
        );
    }

    #[test]
    fn 끝_조각이_맞지_않으면_그대로_둔다() {
        let s = "worktree를 만들었다: C:\\x. 브랜치 없음";
        assert_eq!(
            sentence(
                s,
                "worktree를 만들었다: ",
                &[". 브랜치 ", ")."],
                |_| "?".into()
            ),
            s
        );
    }

    #[test]
    fn 검토_세션과_에이전트_기록을_회사_말로_바꾼다() {
        let l = line(
            r"- 2026-12-14: 검토 세션 노드 9을(를) 열었다. 작업 세션을 fork하지 않은 새 세션이다. 작업 폴더: 카드 worktree C:\데이터 폴더\worktrees\주문 앱\001-가.나.",
        );
        assert_eq!(
            l,
            "- 2026-12-14: 검토 대화를 열었다. 작업 대화와 따로 새로 시작했다."
        );
        let l = line(
            "- 2026-12-14: 상태 진행 → 검토. 작업한 쪽 노드 5. 노드 5의 에이전트가 턴 안에서 했다.",
        );
        assert_eq!(
            l,
            "- 2026-12-14: 상태 진행 → 검토. 작업자 에이전트 대화 5. 에이전트(대화 5)가 했다."
        );
        let l = line(
            "- 2026-12-14: 완료 조건 1 체크: 노드 12번 줄. 노드 12의 에이전트가 턴 안에서 했다.",
        );
        assert!(l.ends_with("에이전트(대화 12)가 했다."), "{l}");
        assert_eq!(
            action("카드 003: 완료 조건 1 체크 (노드 5의 에이전트)"),
            "카드 003: 완료 조건 1 체크 (에이전트가 직접)"
        );
        assert_eq!(
            action("카드 003: 검토 세션 노드 9"),
            "카드 003: 검토 대화 열기"
        );
        assert_eq!(
            line("노드 의 에이전트가 턴 안에서 했다."),
            "노드 의 에이전트가 턴 안에서 했다."
        );
    }

    #[test]
    fn 명령줄_명령이_든_문장을_뺀다() {
        let l = line(
            r"- 2026-12-19: Kept the worktree without deleting it: C:\Data dir\worktreespp-a. Branch dendra/001-a has 1 commits not in parent branch main. Whether to merge is decided with approval (Dendra does not merge). Merge or discard, then clean up with `dndr card cleanup <number>`.",
        );
        assert_eq!(
            l,
            "- 2026-12-19: Kept the working copy. It has changes not yet in the original folder. For a finished card use \"Put into our files\"."
        );
        assert!(!l.contains("dndr"), "{l}");
        let l = line(
            r"- 2026-12-19: worktree를 지우지 않고 남겼다: C:\데이터 폴더\worktrees\앱-가. 이 worktree에서 턴이 진행 중이다. 턴이 끝난 뒤 `dndr card cleanup 1`으로 정리한다.",
        );
        assert_eq!(
            l,
            "- 2026-12-19: 작업 사본은 남겨 두었다. 에이전트가 아직 이 작업 사본에서 일하는 중이다."
        );
        assert_eq!(
            line("Cannot read it. Run `dndr card cleanup 3` later. The record was left as it is."),
            "Cannot read it. The record was left as it is."
        );
        assert_eq!(line("Then `dndr x` runs"), "Then runs");
    }

    #[test]
    fn 완료_알림의_남긴_작업_사본_글은_화면_말이다() {
        let mut ch = Change {
            action: "카드 001: 검토 → 완료".into(),
            notices: vec![
                r"카드 001: worktree를 지우지 않고 남겼다: C:\데이터 폴더\worktrees\앱\001-가. 브랜치 dendra/001-가에 부모 브랜치 main에 없는 커밋 1개가 있다. 합칠지는 승인을 받아 정한다(Dendra는 합치지 않는다). 합치거나 버린 뒤 `dndr card cleanup <번호>`로 정리한다.".into(),
                r"Card 001: Kept the worktree without deleting it: C:\D r\worktrees\a\001-x. Branch dendra/001-x has 1 commits not in parent branch main. Whether to merge is decided with approval (Dendra does not merge). Merge or discard, then clean up with `dndr card cleanup <number>`.".into(),
            ],
            ..Change::none()
        };
        change(&mut ch);
        assert_eq!(
            ch.notices[0],
            "카드 001: 작업 사본은 남겨 두었습니다. 아직 원본 폴더에 들어가지 않은 바뀜이 있습니다. 끝낸 카드는 \"회사 자료에 넣기\"로 넣을 수 있습니다."
        );
        assert_eq!(
            ch.notices[1],
            "Card 001: Kept the working copy. It has changes not yet in the original folder. For a finished card use \"Put into our files\"."
        );
        assert_eq!(
            line(
                r"- 2026-12-20: worktree를 지우지 않고 남겼다: C:\w\001. 이 worktree에서 턴이 진행 중이다."
            ),
            "- 2026-12-20: 작업 사본은 남겨 두었다. 에이전트가 아직 이 작업 사본에서 일하는 중이다."
        );
    }

    #[test]
    fn 저장_알림은_대화를_이었다고_보인다() {
        for (from, to) in [
            (
                "카드 001: 노드 1 세션 연결",
                "카드 001의 작업 대화를 열었습니다",
            ),
            (
                "Card 001: link node 1 session",
                "Opened the work chat of card 001",
            ),
            (
                "Card 001: review session node 2",
                "Opened the review chat of card 001",
            ),
            (
                "카드 001: 검토 세션 노드 2",
                "카드 001의 검토 대화를 열었습니다",
            ),
        ] {
            let mut r = Response::CardChange {
                change: Box::new(Change {
                    action: from.into(),
                    ..Change::none()
                }),
            };
            response(&mut r);
            let Response::CardChange { change } = r else {
                unreachable!()
            };
            assert_eq!(change.action, to);
        }
    }

    #[test]
    fn 카드_기록의_대화_번호는_작업_대화와_검토_대화로_부른다() {
        for (from, to) in [
            (
                "상태 진행 → 검토. 작업자 에이전트 대화 1. 에이전트(대화 1)가 했다.",
                "상태 진행 → 검토. 작업자 에이전트. 에이전트(작업 대화)가 했다.",
            ),
            (
                "박 대표가 확인했다(에이전트 대화 1의 작업). 검토 대화 3이 맞다고 했다.",
                "박 대표가 확인했다(작업 대화의 작업). 검토 대화가 맞다고 했다.",
            ),
            ("에이전트 대화 3을 열었다.", "검토 대화를 열었다."),
            ("에이전트 대화 9이 했다.", "에이전트 대화 9이 했다."),
            (
                "Done by the agent (chat 1). Result of review chat 3: matches.",
                "Done by the agent (work chat). Result of the review chat: matches.",
            ),
            ("Agent chat 1 opened.", "The work chat opened."),
            (
                "Result of review chat 7: ok.",
                "Result of review chat 7: ok.",
            ),
        ] {
            assert_eq!(inner::chats(from, Some(1), &[3]), to, "{from}");
        }
        let mut c: Card = serde_json::from_value(serde_json::json!({
            "number": 1, "file": "f", "title": "t", "state_text": "검토", "node_id": 1,
            "reviewers": [3], "workers": [], "conditions": [],
            "log": ["- 2026-12-20: 상태 검토 → 완료. 박 대표가 확인했다(노드 1의 작업)."],
        }))
        .unwrap();
        card(&mut c);
        assert_eq!(
            c.log[0],
            "- 2026-12-20: 상태 검토 → 완료. 박 대표가 확인했다(작업 대화의 작업)."
        );
    }

    #[test]
    fn 웹으로_가는_카드에_작업한_대화의_번호가_따로_간다() {
        let mut c: Card = serde_json::from_value(serde_json::json!({
            "number": 1, "file": "f", "title": "t", "state_text": "진행", "node_id": 1,
            "reviewers": [4], "conditions": [], "log": [],
            "workers": ["노드 1", "노드 2", "node 3", "노드 7@3f9a0c12", "박 대리"],
        }))
        .unwrap();
        let mut list = Response::Cards {
            cards: vec![c.clone()],
            problems: Vec::new(),
            unrecorded: 0,
        };
        response(&mut list);
        let Response::Cards { cards, .. } = list else {
            unreachable!()
        };
        assert_eq!(cards[0].worker_nodes, [1, 2, 3]);
        card(&mut c);
        assert_eq!(c.worker_nodes, [1, 2, 3]);
        assert!(!c.workers[1].starts_with("노드 "), "{:?}", c.workers);
    }

    #[test]
    fn 에이전트가_쓴_검토_결과의_본문은_바꾸지_않는다() {
        for (from, to) in [
            (
                "- 2026-12-20: Review result (agent of review session node 2): 1) Committed on the card branch: \
                 matches (`git log` shows it). 2) `drafts/a.md` exists: matches.",
                "- 2026-12-20: Result of review chat 2: 1) Committed on the card branch: matches (git log shows \
                 it). 2) drafts/a.md exists: matches.",
            ),
            (
                "- 2026-12-20: 검토 결과(검토 세션 노드 4의 에이전트): 1) 카드 브랜치에 커밋했다: 맞음. `초안.md`",
                "- 2026-12-20: 검토 대화 4의 결과: 1) 카드 브랜치에 커밋했다: 맞음. 초안.md",
            ),
            (
                "- 2026-12-20: 기록(노드 3의 에이전트): 세션에서 커밋했다.",
                "- 2026-12-20: 에이전트(대화 3)의 기록: 세션에서 커밋했다.",
            ),
        ] {
            assert_eq!(line(from), to, "{from}");
        }
        assert_ne!(
            line("- 2026-12-20: 카드 브랜치에 커밋했다."),
            "- 2026-12-20: 카드 브랜치에 커밋했다."
        );
    }

    #[test]
    fn 웹으로_가는_카드에_긴_기록_줄의_줄인_글이_함께_간다() {
        let review = format!(
            "- 2026-12-20: Review result (agent of review session node 2): {}",
            "1) A draft reply for each request is in drafts/refund-replies.md: matches. ".repeat(8)
        );
        let mut c: Card = serde_json::from_value(serde_json::json!({
            "number": 1, "file": "board/cards/001.md", "title": "t", "state_text": "검토",
            "workers": [], "conditions": [],
            "log": ["- 2026-12-20: Created. Requested by Mina Park.", review],
        }))
        .unwrap();
        card(&mut c);
        assert_eq!(c.log.len(), c.log_short.len());
        assert_eq!(c.log_short[0], None);
        let short = c.log_short[1].as_deref().unwrap();
        assert!(
            short.starts_with("- 2026-12-20: Result of review chat 2: 1) "),
            "{short}"
        );
        assert!(short.ends_with('…'), "{short}");
        assert!(
            c.log[1].starts_with("- 2026-12-20: Result of review chat 2: "),
            "{}",
            c.log[1]
        );
        assert!(c.log[1].len() > short.len());
        let mut c: Card = serde_json::from_value(serde_json::json!({
            "number": 1, "file": "f", "title": "t", "state_text": "",
            "workers": [], "conditions": [], "log": ["- 2026-12-20: 만들었다."],
        }))
        .unwrap();
        card(&mut c);
        assert!(c.log_short.is_empty());
        assert!(!serde_json::to_string(&c).unwrap().contains("log_short"));
    }

    #[test]
    fn 권한_설명의_worktree를_화면_말로_바꾼다() {
        let mut v = dendra_core::law::View::of_node(&dendra_core::law::NodeLaw::no_role(), None);
        v.os_wall = Some("OS isolation: low integrity level (Low, when Claude starts in a card worktree). Outside a card worktree, it starts without run commands".into());
        let mut ko = v.clone();
        ko.os_wall = Some(r"OS 격리: 낮은 무결성 수준(Low, Claude가 카드 worktree에서 뜰 때). 작업 폴더가 Dendra가 만든 카드 worktree(<데이터 폴더>\worktrees\<서비스>\<카드>)가 아님".into());
        let mut r = Response::Roles {
            roles: vec![ko],
            node: Some(Box::new(v)),
            gaps: vec![
                "Needs checking: that Medium sessions in a card worktree do not load hooks".into(),
            ],
            reviews: Vec::new(),
        };
        response(&mut r);
        let Response::Roles {
            roles, node, gaps, ..
        } = r
        else {
            unreachable!()
        };
        assert_eq!(
            node.unwrap().os_wall.unwrap(),
            "OS isolation: low integrity level (Low, when Claude starts in a card's working copy). Outside a card's working copy, it starts without run commands"
        );
        assert_eq!(
            roles[0].os_wall.as_deref().unwrap(),
            r"OS 격리: 낮은 무결성 수준(Low, Claude가 카드 작업 사본에서 뜰 때). 작업 폴더가 Dendra가 만든 카드 작업 사본(<데이터 폴더>\worktrees\<서비스>\<카드>)가 아님"
        );
        assert!(!gaps[0].contains("worktree"), "{}", gaps[0]);
    }
}

#[cfg(test)]
mod command_tests {
    #[test]
    fn 화면의_알림에는_폴더_주소가_없다() {
        for l in dendra_core::lang::ALL {
            dendra_core::lang::with(l, || {
                let why = dendra_core::t!(
                    "작업 폴더가 Dendra가 만든 카드 worktree(<데이터 폴더>\\worktrees\\<서비스>\\<카드>)가 아님: {path}",
                    path = r"D:\work\Dendra Demo\한글 회사\company"
                );
                let head = dendra_core::lang::text(l, dendra_core::law::NO_LOW);
                let mut s = format!("{head}: {why}");
                super::notice_words(&mut s);
                assert!(!s.contains('\\') && !s.contains("company"), "{s}");
                assert_eq!(
                    s,
                    dendra_core::t!(
                        "이 일은 명령 실행 없이 합니다. 명령이 필요하면 새 일을 만들 때 서비스를 고르십시오."
                    )
                );
                let mut s = format!("{head}: D:\\x y\\obj: 거부됨");
                super::notice_words(&mut s);
                assert!(!s.contains("D:"), "{s}");
            });
        }
        let mut s = r"사본을 되돌렸습니다: \\?\C:\Users\kim\a b (x86)\대화.jsonl. 끝 https://a.example/b (C:/Users/kim/회사)".to_string();
        super::notice_words(&mut s);
        assert_eq!(
            s,
            "사본을 되돌렸습니다: 대화.jsonl. 끝 https://a.example/b (회사)"
        );
        let mut s =
            String::from("인력계획 낡음: 마지막 인력계획(기준 커밋 4daf9ce) 뒤에 바뀌었습니다.");
        super::notice_words(&mut s);
        assert!(!s.contains("4daf9ce") && !s.contains("낡음"), "{s}");
    }

    #[test]
    fn 화면의_알림에는_git_명령이_없다() {
        let mut r = dendra_core::proto::Response::Error {
            message: "설정이 켜져 있습니다. 까닭이 없으면 `git config --unset x.y`로 끈다. 그다음 다시 켭니다.".into(),
        };
        super::response(&mut r);
        let dendra_core::proto::Response::Error { message } = r else {
            panic!()
        };
        assert!(message.starts_with("설정이 켜져 있습니다."), "{message}");
        assert!(message.contains("다시 켭니다."), "{message}");
        assert!(!message.contains("git"), "{message}");
        assert!(message.ends_with("전해 주십시오."), "{message}");
    }
}
