const LONG: usize = 280;
const SHORT: usize = 200;

pub(super) fn line(s: &str) -> String {
    let mut t = numbered(
        s,
        "검토 결과(검토 세션 노드 ",
        "의 에이전트): ",
        |n| format!("검토 대화 {n}의 결과: "),
    );
    t = numbered(
        &t,
        "Review result (agent of review session node ",
        "): ",
        |n| format!("Result of review chat {n}: "),
    );
    t = numbered(&t, "기록(노드 ", "의 에이전트): ", |n| {
        format!("에이전트(대화 {n})의 기록: ")
    });
    t = numbered(&t, "Note (agent of node ", "): ", |n| {
        format!("Note from the agent (chat {n}): ")
    });
    t = numbered(
        &t,
        "노드 ",
        "의 에이전트가 턴 안에서 했다.",
        |n| format!("에이전트(대화 {n})가 했다."),
    );
    t = numbered(&t, "the agent of node ", " within its turn.", |n| {
        format!("the agent (chat {n}).")
    });
    t = numbered(
        &t,
        "Opened card session node ",
        ". Recorded it in Worked by.",
        |_| "Opened the agent chat. Recorded it as the worker.".into(),
    );
    t = numbered(&t, "Linked card node ", ".", |_| {
        "Added a place for the agent chat.".into()
    });
    for (from, to) in [
        ("이 카드의 작업 세션에", "이 카드의 작업 대화에"),
        ("this card's work session", "this card's work chat"),
    ] {
        t = t.replace(from, to);
    }
    t
}

pub(super) fn note_body(s: &str) -> Option<usize> {
    [
        ("검토 결과(검토 세션 노드 ", "의 에이전트): "),
        ("Review result (agent of review session node ", "): "),
        ("기록(노드 ", "의 에이전트): "),
        ("Note (agent of node ", "): "),
        ("검토 대화 ", "의 결과: "),
        ("Result of review chat ", ": "),
        ("에이전트(대화 ", ")의 기록: "),
        ("Note from the agent (chat ", "): "),
    ]
    .iter()
    .filter_map(|(head, tail)| {
        let i = s.find(head)?;
        let after = &s[i + head.len()..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        (digits > 0 && after[digits..].starts_with(tail))
            .then_some(i + head.len() + digits + tail.len())
    })
    .min()
}

fn numbered(s: &str, head: &str, tail: &str, f: impl Fn(&str) -> String) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find(head) {
        let after = &rest[i + head.len()..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        let glued = rest[..i]
            .chars()
            .last()
            .or_else(|| out.chars().last())
            .is_some_and(|c| {
                c.is_ascii_alphanumeric() && head.starts_with(|h: char| h.is_ascii_alphabetic())
            });
        out.push_str(&rest[..i]);
        if digits > 0 && !glued && after[digits..].starts_with(tail) {
            out.push_str(&f(&after[..digits]));
            rest = &after[digits + tail.len()..];
        } else {
            out.push_str(head);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

pub(super) fn action(s: &str) -> Option<String> {
    let (card, rest) = s.split_once(": ")?;
    let no = card
        .strip_prefix("카드 ")
        .or_else(|| card.strip_prefix("Card "))
        .or_else(|| card.strip_prefix("card "))?;
    if no.is_empty() || !no.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let num =
        |t: &str| (!t.is_empty() && t.bytes().all(|b| b.is_ascii_digit())).then(|| t.to_string());
    if rest
        .strip_prefix("노드 ")
        .and_then(|r| {
            r.strip_suffix(" 세션 연결")
                .or_else(|| r.strip_suffix(" 연결"))
        })
        .and_then(num)
        .is_some()
    {
        return Some(format!("카드 {no}의 작업 대화를 열었습니다"));
    }
    if rest.strip_prefix("검토 세션 노드 ").and_then(num).is_some() {
        return Some(format!("카드 {no}의 검토 대화를 열었습니다"));
    }
    if rest
        .strip_prefix("link node ")
        .and_then(|r| r.strip_suffix(" session").or(Some(r)))
        .and_then(num)
        .is_some()
    {
        return Some(format!("Opened the work chat of card {no}"));
    }
    if rest
        .strip_prefix("review session node ")
        .and_then(num)
        .is_some()
    {
        return Some(format!("Opened the review chat of card {no}"));
    }
    None
}

pub(super) fn chats(s: &str, own: Option<i64>, reviewers: &[i64]) -> String {
    let name = |n: &str| -> Option<(&'static str, &'static str)> {
        let n: i64 = n.parse().ok()?;
        if Some(n) == own {
            Some(("작업 대화", "the work chat"))
        } else if reviewers.contains(&n) {
            Some(("검토 대화", "the review chat"))
        } else {
            None
        }
    };
    let mut t = s.to_string();
    t = renamed(&t, "작업자 에이전트 대화 ", "", |n| {
        name(n).map(|_| "작업자 에이전트".to_string())
    });
    t = renamed(&t, "에이전트(대화 ", ")", |n| {
        name(n).map(|(ko, _)| format!("에이전트({ko})"))
    });
    for head in ["에이전트 대화 ", "검토 대화 "] {
        t = renamed(&t, head, "", |n| name(n).map(|(ko, _)| ko.to_string()));
    }
    t = renamed(&t, "Agent (chat ", ")", |n| {
        name(n).map(|(_, en)| format!("Agent ({})", &en[4..]))
    });
    t = renamed(&t, "(chat ", ")", |n| {
        name(n).map(|(_, en)| format!("({})", &en[4..]))
    });
    for head in ["agent chat ", "review chat "] {
        t = renamed(&t, head, "", |n| name(n).map(|(_, en)| en.to_string()));
    }
    for head in ["Agent chat ", "Review chat "] {
        t = renamed(&t, head, "", |n| {
            name(n).map(|(_, en)| format!("The{}", &en[3..]))
        });
    }
    t
}

fn renamed(s: &str, head: &str, tail: &str, f: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find(head) {
        let after = &rest[i + head.len()..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        out.push_str(&rest[..i]);
        let to = (digits > 0 && after[digits..].starts_with(tail))
            .then(|| f(&after[..digits]))
            .flatten();
        let Some(to) = to else {
            out.push_str(head);
            rest = after;
            continue;
        };
        out.push_str(&to);
        let mut next = &after[digits + tail.len()..];
        if tail.is_empty() && to.ends_with('화') {
            for (from, into) in [("이", "가"), ("을", "를"), ("은", "는"), ("과", "와")] {
                if let Some(r) = next.strip_prefix(from) {
                    out.push_str(into);
                    next = r;
                    break;
                }
            }
        }
        rest = next;
    }
    out.push_str(rest);
    out
}

pub(super) fn short(line: &str) -> Option<String> {
    let body_at = line.find(": ").map_or(0, |i| i + 2);
    let body = &line[body_at..];
    if body.chars().count() <= LONG {
        return None;
    }
    let cut = body
        .char_indices()
        .nth(SHORT)
        .map_or(body.len(), |(i, _)| i);
    let head = &body[..cut];
    let half = head.len() / 2;
    let at = [" / ", ". ", ", ", " "]
        .iter()
        .find_map(|sep| {
            head.rfind(sep)
                .filter(|&i| i >= half)
                .map(|i| if *sep == ". " { i + 1 } else { i })
        })
        .unwrap_or(cut);
    let kept = head[..at].trim_end();
    let gap = if kept.ends_with('.') { " " } else { "" };
    Some(format!("{}{kept}{gap}…", &line[..body_at]))
}

#[cfg(test)]
mod tests {
    use super::super::line as web_line;

    #[test]
    fn 웹_카드_기록의_안쪽_말을_화면_말로_바꾼다() {
        let cases = [
            (
                "- 2026-12-20: Review result (agent of review session node 2): 1) A draft: matches.",
                "- 2026-12-20: Result of review chat 2: 1) A draft: matches.",
            ),
            (
                "- 2026-12-20: 검토 결과(검토 세션 노드 2의 에이전트): 1) 답장 초안: 맞음.",
                "- 2026-12-20: 검토 대화 2의 결과: 1) 답장 초안: 맞음.",
            ),
            (
                "- 2026-12-20: 기록(노드 3의 에이전트): 파일을 나눴다.",
                "- 2026-12-20: 에이전트(대화 3)의 기록: 파일을 나눴다.",
            ),
            (
                "- 2026-12-20: Note (agent of node 3): split the file.",
                "- 2026-12-20: Note from the agent (chat 3): split the file.",
            ),
            (
                "- 2026-12-20: Checked done-when condition 1: The month is correct. Done by the agent of node 2 within its turn.",
                "- 2026-12-20: Checked done-when condition 1: The month is correct. Done by the agent (chat 2).",
            ),
            (
                "- 2026-12-20: Status doing → review. Worked by node 1. Done by the agent of node 1 within its turn.",
                "- 2026-12-20: Status doing → review. Worked by agent chat 1. Done by the agent (chat 1).",
            ),
            (
                "- 2026-12-20: 완료 조건 1 체크: 파일로 남긴다. 노드 1의 에이전트가 턴 안에서 했다.",
                "- 2026-12-20: 완료 조건 1 체크: 파일로 남긴다. 에이전트(대화 1)가 했다.",
            ),
            (
                "- 2026-12-20: Status waiting → doing. Worked by node 1. Reason: a person sent work to this card's work session.",
                "- 2026-12-20: Status waiting → doing. Worked by agent chat 1. Reason: a person sent work to this card's work chat.",
            ),
            (
                "- 2026-12-20: 상태 대기 → 진행. 작업한 쪽 노드 1. 사유: 사람이 이 카드의 작업 세션에 일을 보냄.",
                "- 2026-12-20: 상태 대기 → 진행. 작업자 에이전트 대화 1. 사유: 사람이 이 카드의 작업 대화에 일을 보냄.",
            ),
            (
                "- 2026-12-20: Opened card session node 1. Recorded it in Worked by.",
                "- 2026-12-20: Opened the agent chat. Recorded it as the worker.",
            ),
            (
                "- 2026-12-20: Status waiting → doing. Linked card node 4.",
                "- 2026-12-20: Status waiting → doing. Added a place for the agent chat.",
            ),
        ];
        for (from, to) in cases {
            assert_eq!(web_line(from), to, "{from}");
        }
        for (from, _) in cases {
            let l = web_line(from);
            for gone in [
                "turn",
                "session",
                "세션",
                "노드",
                "턴 안",
                "의 에이전트)",
                "node ",
            ] {
                assert!(!l.contains(gone), "{gone}: {l}");
            }
        }
        assert_eq!(
            super::line("Review result (agent of review session node x): a"),
            "Review result (agent of review session node x): a"
        );
        assert_eq!(super::line("subnode 3"), "subnode 3");
    }

    #[test]
    fn 저장_알림은_카드의_작업_대화와_검토_대화를_열었다고_말한다() {
        let cases = [
            (
                "카드 001: 노드 1 세션 연결",
                "카드 001의 작업 대화를 열었습니다",
            ),
            (
                "카드 001: 노드 12 연결",
                "카드 001의 작업 대화를 열었습니다",
            ),
            (
                "카드 001: 검토 세션 노드 2",
                "카드 001의 검토 대화를 열었습니다",
            ),
            (
                "카드 007: 검토 세션 노드 13",
                "카드 007의 검토 대화를 열었습니다",
            ),
            (
                "Card 001: link node 1 session",
                "Opened the work chat of card 001",
            ),
            ("Card 001: link node 4", "Opened the work chat of card 001"),
            (
                "Card 001: review session node 2",
                "Opened the review chat of card 001",
            ),
        ];
        for (from, to) in cases {
            assert_eq!(super::action(from).as_deref(), Some(to), "{from}");
        }
        for other in [
            "카드 001: 대기 → 진행",
            "Card 001: link Kim session",
            "카드 001: worktree",
            "Card x: link node 1",
        ] {
            assert_eq!(super::action(other), None, "{other}");
        }
    }

    #[test]
    fn 긴_기록_줄은_앞만_줄인_글을_준다() {
        let long = format!(
            "- 2026-12-20: 검토 대화 2의 결과: {}",
            (1..=12)
                .map(|i| format!("{i}) 조건 {i}번은 파일을 열어 읽어 보니 요청과 맞음"))
                .collect::<Vec<_>>()
                .join(" / ")
        );
        let s = super::short(&long).unwrap();
        assert!(
            s.starts_with("- 2026-12-20: 검토 대화 2의 결과: 1) "),
            "{s}"
        );
        assert!(s.ends_with('…'), "{s}");
        assert!(!s.contains(" / …") && !s.ends_with(" …"), "{s}");
        assert!(s.chars().count() < 240, "{}", s.chars().count());
        assert!(long.starts_with(s.trim_end_matches('…')), "{s}");
        assert_eq!(
            super::short("- 2026-12-20: 만들었다. 요청자 박 대표."),
            None
        );
        let solid = format!("- 2026-12-20: {}", "가".repeat(400));
        let s = super::short(&solid).unwrap();
        assert_eq!(s, format!("- 2026-12-20: {}…", "가".repeat(200)));
        let sentences = format!(
            "- 2026-12-20: {}",
            "조건 하나는 파일을 읽어 보니 맞음이다. ".repeat(20)
        );
        let s = super::short(&sentences).unwrap();
        assert!(s.ends_with("맞음이다. …"), "{s}");
    }
}
