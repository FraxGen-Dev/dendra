use dendra_core::proto::curator::Agreed;

use super::{facts, forms, rules, stems};
use crate::session::Sessions;

const SHORT_LINES: usize = 6;
const SHORT_CHARS: usize = 400;
const YES_CHARS: usize = 30;

fn numbers(s: &str) -> Vec<&str> {
    s.split(|c: char| !c.is_ascii_digit())
        .filter(|w| !w.is_empty())
        .collect()
}

fn short_plain(m: &str) -> bool {
    let lines: Vec<&str> = m.lines().filter(|l| !l.trim().is_empty()).collect();
    lines.len() <= SHORT_LINES
        && m.chars().count() <= SHORT_CHARS
        && !lines.iter().any(|l| l.trim_start().starts_with(['>', '`']))
}

fn looks_pasted(p: &str) -> bool {
    let low = p.to_lowercase();
    p.lines()
        .any(|l| l.trim_start().starts_with(['[', '"', '“', '「', '|', '#']))
        || [
            "안녕하세요",
            "감사합니다",
            "드림",
            "보낸 사람",
            "제목:",
            "from:",
            "subject:",
            "dear ",
            "regards",
        ]
        .iter()
        .any(|w| low.contains(w))
}

fn paragraphs(m: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![String::new()];
    let mut fence = false;
    for l in m.lines() {
        let t = l.trim_start();
        let mark = t.starts_with("```") || t.starts_with("~~~");
        fence ^= mark;
        if mark || fence || t.is_empty() {
            out.push(String::new());
        } else if let Some(p) = out.last_mut() {
            p.push_str(l);
            p.push('\n');
        }
    }
    out.retain(|p| !p.is_empty());
    out
}

fn own_parts(m: &str) -> Vec<String> {
    if short_plain(m) {
        return vec![m.to_string()];
    }
    let p = paragraphs(m);
    let own = |x: &String| short_plain(x) && !looks_pasted(x);
    let mut out: Vec<String> = p.first().filter(|x| own(x)).cloned().into_iter().collect();
    if p.len() > 1 {
        out.extend(
            p.last()
                .filter(|x| own(x) && x.lines().count() <= 2)
                .cloned(),
        );
    }
    out
}

pub(super) fn in_one_message(line: &str, sources: &[String]) -> bool {
    let want = stems(line);
    sources.iter().flat_map(|m| own_parts(m)).any(|m| {
        let have = stems(&m);
        let hit = want.iter().filter(|w| have.contains(*w)).count();
        let said = numbers(&m);
        hit >= 3 && hit * 5 >= want.len() * 2 && numbers(line).iter().all(|n| said.contains(n))
    })
}

pub(super) fn unsaid(line: &str, old: &str, sources: &[String]) -> Vec<String> {
    use dendra_core::personal::links::values;
    let mut m = facts::whole_days(&format!("{old}\n{}", sources.join("\n")));
    for w in forms::said_as(&m, line) {
        m.push('\n');
        m.push_str(&w);
    }
    let (have, known) = (numbers(&m), values(&m));
    let same: Vec<_> = values(line)
        .into_iter()
        .filter(|v| known.iter().any(|k| k.same(v)))
        .map(|v| v.at)
        .collect();
    let mut out: Vec<String> = Vec::new();
    for n in numbers(line) {
        let at = n.as_ptr() as usize - line.as_ptr() as usize;
        if !have.contains(&n) && !same.iter().any(|s| s.0 <= at && at < s.1) {
            out.push(n.to_string());
        }
    }
    let days = forms::day_runs(&m).concat();
    out.extend(
        forms::day_runs(line)
            .into_iter()
            .filter(|r| !r.chars().all(|c| days.contains(c))),
    );
    out.dedup();
    out
}

pub(super) fn reworded(line: &str, message: &str) -> bool {
    retold(line, message, false)
}

pub(super) fn only_negated(line: &str, message: &str) -> bool {
    !retold(line, message, false) && retold(line, message, true)
}

fn retold(line: &str, message: &str, negated: bool) -> bool {
    let want = stems(line);
    let said = [message.to_string()];
    short_plain(message)
        && !looks_pasted(message)
        && super::sentences_of(&said).any(|s| {
            let have = stems(s);
            want.iter().filter(|w| have.contains(*w)).count() >= 2
                && (negated || negations(line) == 0 || negations(s) > 0)
        })
        && unsaid(line, "", &said).is_empty()
}

const YES: [&str; 29] = [
    "응",
    "어",
    "네",
    "넵",
    "넹",
    "예",
    "그래",
    "그래요",
    "좋아",
    "좋아요",
    "좋습니다",
    "맞아",
    "맞아요",
    "오케이",
    "ㅇㅇ",
    "ㅇㅋ",
    "그렇게",
    "그리",
    "올려",
    "올려줘",
    "해줘",
    "정하자",
    "그러자",
    "yes",
    "yeah",
    "yep",
    "ok",
    "okay",
    "sure",
];
const BUT_IN: [&str; 12] = [
    "말고", "대신", "지만", "는데", "근데", "다만", "아니", "않", "말아", "바꿔", "고쳐", "나중",
];
const BUT_WORDS: [&str; 16] = [
    "안",
    "못",
    "마",
    "마세요",
    "빼고",
    "빼",
    "but",
    "instead",
    "not",
    "don't",
    "dont",
    "no",
    "except",
    "however",
    "only",
    "later",
];

pub(super) fn is_yes(message: &str) -> bool {
    let m = message.trim().to_lowercase();
    if m.is_empty()
        || m.chars().count() > YES_CHARS
        || m.contains('?')
        || m.chars().any(|c| c.is_ascii_digit())
        || BUT_IN.iter().any(|w| m.contains(w))
    {
        return false;
    }
    let words: Vec<&str> = m
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .collect();
    words.first().is_some_and(|w| YES.contains(w)) && !words.iter().any(|w| BUT_WORDS.contains(w))
}

pub(super) fn negations(s: &str) -> usize {
    let low = s.to_lowercase().replace('’', "'");
    let inside: usize = [
        "않", "지 마", "지 말", "말고", "마라", "없", "못", "금지", "아니", "n't",
    ]
    .iter()
    .map(|w| low.matches(w).count())
    .sum();
    let inside = inside - low.matches("지 말고").count();
    inside
        + low
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| matches!(*w, "안" | "not" | "never" | "no" | "without"))
            .count()
}

fn is_line(said: &str, line: &str) -> bool {
    let have = stems(said);
    rules::near_equal(said, line)
        && negations(said) == negations(line)
        && stems(line).iter().all(|w| have.contains(w))
}

fn pieces(l: &str) -> Vec<String> {
    let l = l
        .trim()
        .trim_start_matches(['-', '*', '•'])
        .replace("**", "");
    let mut out: Vec<String> = Vec::new();
    for (open, close) in [
        ('"', '"'),
        ('“', '”'),
        ('\'', '\''),
        ('「', '」'),
        ('`', '`'),
    ] {
        let mut rest = l.as_str();
        while let Some(a) = rest.find(open) {
            let tail = &rest[a + open.len_utf8()..];
            let Some(b) = tail.find(close) else { break };
            out.push(tail[..b].trim().to_string());
            rest = &tail[b + close.len_utf8()..];
        }
    }
    out.push(
        l.trim()
            .trim_matches(['"', '“', '”', '\'', '「', '」', '`', ' '])
            .to_string(),
    );
    out.extend(
        l.split_inclusive(['!', '?'])
            .flat_map(|s| s.split(". "))
            .map(|s| s.trim().to_string()),
    );
    out.retain(|s| !s.is_empty());
    out
}

fn about_rule(l: &str) -> bool {
    let low = l.to_lowercase();
    low.contains("규칙") || low.contains("rule")
}

fn has(l: &str, words: &[&str]) -> bool {
    let low = l.to_lowercase();
    words.iter().any(|w| low.contains(w))
}

fn asks(l: &str) -> bool {
    has(
        l,
        &[
            "?",
            "？",
            "여쭙",
            "여쭤",
            "까요",
            "올릴지",
            "말씀해",
            "올리라고",
            "해 주시면",
            "해주시면",
            "하시면",
            "정하시려면",
            "shall i",
            "should i",
            "do you want",
            "want me",
            "if you",
            "let me know",
            "say yes",
        ],
    )
}

fn offers(l: &str) -> bool {
    has(
        l,
        &[
            "올리", "올릴", "올려", "올립", "정하", "정할", "정해", "넣", "add", "propos", "put",
            "make", "save", "set ",
        ],
    )
}

fn rule_ask(l: &str) -> bool {
    about_rule(l) && asks(l) && offers(l)
}

fn names_another(l: &str, line: &str) -> bool {
    [
        ('"', '"'),
        ('“', '”'),
        ('\'', '\''),
        ('「', '」'),
        ('`', '`'),
    ]
    .iter()
    .any(|(open, close)| {
        let mut rest = l;
        while let Some(a) = rest.find(*open) {
            let tail = &rest[a + open.len_utf8()..];
            let Some(b) = tail.find(*close) else { break };
            if tail[..b].chars().count() >= 8 && !is_line(&tail[..b], line) {
                return true;
            }
            rest = &tail[b + close.len_utf8()..];
        }
        false
    })
}

fn other_question(l: &str) -> bool {
    !about_rule(l)
        && l.split_inclusive(['?', '？', '!'])
            .flat_map(|s| s.split(". "))
            .filter(|s| s.contains(['?', '？']))
            .any(|s| {
                !has(
                    s,
                    &[
                        "어떻게",
                        "무엇",
                        "뭘",
                        "언제",
                        "어디",
                        "누가",
                        "누구",
                        "왜",
                        "얼마",
                        "몇",
                        "어느",
                        "어떤",
                        "how ",
                        "what ",
                        "when ",
                        "where ",
                        "who ",
                        "why ",
                        "which ",
                    ],
                )
            })
}

pub(super) fn shown(answer: &str, line: &str) -> Option<String> {
    let mut fence = false;
    let lines: Vec<&str> = answer
        .lines()
        .filter(|l| {
            let t = l.trim_start();
            if t.starts_with("```") || t.starts_with("~~~") {
                fence = !fence;
                return false;
            }
            !fence && !t.is_empty() && !t.starts_with("<!--")
        })
        .collect();
    let quoted = |k: usize| lines[k].trim_start().starts_with('>');
    let blocks = (0..lines.len())
        .filter(|&i| quoted(i) && (i == 0 || !quoted(i - 1)))
        .count();
    for (k, l) in lines.iter().enumerate() {
        let text = l.trim_start().trim_start_matches(['>', ' ']);
        let Some(said) = pieces(text).into_iter().find(|p| is_line(p, line)) else {
            continue;
        };
        let asked = if quoted(k) {
            let start = (0..k).rev().find(|i| !quoted(*i)).map_or(0, |i| i + 1);
            let end = (k..lines.len())
                .find(|i| !quoted(*i))
                .unwrap_or(lines.len());
            let block = lines[start..end]
                .iter()
                .filter(|x| !x.trim_start().trim_start_matches(['>', ' ']).is_empty())
                .count();
            block <= 3
                && (start.checked_sub(1).is_some_and(|i| rule_ask(lines[i]))
                    || lines.get(end).is_some_and(|x| rule_ask(x))
                    || (blocks == 1
                        && lines[end..]
                            .iter()
                            .any(|x| rule_ask(x) && !names_another(x, line))))
        } else {
            (k.saturating_sub(1)..lines.len().min(k + 2)).any(|i| !quoted(i) && rule_ask(lines[i]))
        };
        if !asked {
            continue;
        }
        let other = (k + 1..lines.len()).any(|i| !quoted(i) && other_question(lines[i]));
        if !other {
            return Some(said);
        }
    }
    None
}

pub(super) fn agreed(sessions: &Sessions, node: i64, line: &str) -> Option<Agreed> {
    let yes = sessions.turn_request(node).filter(|m| is_yes(m))?;
    let answer = sessions.store().last_person_answer(node).ok()??;
    shown(&answer, line).map(|said| Agreed {
        said,
        yes: yes.trim().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const REAL: &str = "영업 최과장이 가나포장에 하자보수 2년 무상이라고 말해뒀대. 원래 1년이고 예외는 내가 승인해야만 되는거야. 고객한테 뭐라고 할지 짧게";
    const LINE: &str = "하자보수 기간 예외는 승인자가 승인하기 전에는 고객에게 약속하지 않는다";

    #[test]
    fn 한_메시지에_나눠_말한_규칙() {
        let src = [REAL.to_string()];
        for line in [
            "하자보수 기간 예외(연장 등)는 승인자가 승인하기 전에는 고객에게 약속하지 않는다",
            "하자보수 기간 예외는 승인자가 승인해야만 고객에게 약속할 수 있다",
        ] {
            assert!(in_one_message(line, &src), "{line}");
        }
        assert!(!in_one_message("하자보수 예외는 5년까지 고객 승인", &src));
        let split = [
            "하자보수 이야기야".to_string(),
            "예외는 승인 받아".to_string(),
        ];
        assert!(!in_one_message("하자보수 예외는 승인 받는다", &split));
        let paste = [format!("받은 메일이야\n{}{REAL}", "안녕하세요\n".repeat(8))];
        assert!(!in_one_message(LINE, &paste));
        assert!(!in_one_message(LINE, &[format!("이 글 봐\n> {REAL}")]));
        assert!(!in_one_message("새 라이브러리는 팀장 승인", &src));
    }

    #[test]
    fn 다듬어_적은_말은_받고_지어낸_것은_아니다() {
        let undo =
            "판 하나 무를 때 쓰는 거 이름을 되돌리기로 바꿨어. 처음 받았을 때 뜰 설명 한 줄 줘";
        let level =
            "이제 게임 안에선 10단계 말고 10판 이렇게 쓰자. 10까지 깨면 선물 준다는 문구 좀 뽑아봐";
        assert!(reworded(
            "퍼즐앱에서 방금 둔 한 수를 무르는 기능의 이름은 '되돌리기'로 쓴다",
            undo
        ));
        assert!(reworded(
            "게임 안 글에서는 레벨을 '10단계'가 아니라 '10판'처럼 '판'으로 쓴다",
            level
        ));
        for bad in [
            "게임 안에서는 '20판'처럼 '판'으로 쓴다",
            "게임 문구는 금요일에 '10판'으로 고친다",
            "선물은 승인 없이 준다",
        ] {
            assert!(!reworded(bad, level), "{bad}");
        }
        assert!(!reworded("기능의 이름은 '되돌리기'로 쓰지 않는다", undo));
        let more = "판을 무르는 기능의 이름은 '취소'가 아니라 '되돌리기'로 쓴다";
        assert!(!reworded(more, undo) && only_negated(more, undo));
        assert!(!only_negated("새 라이브러리는 승인 없이 쓰지 않는다", undo));
        let paste = format!("이 메일 봐 줘\n> {undo}");
        assert!(!reworded("기능의 이름은 '되돌리기'로 쓴다", &paste));
    }

    #[test]
    fn 말하지_않은_수와_요일을_짚는다() {
        let said = ["이제 물품점검은 수요일 오전에 하자".to_string()];
        let old = "물품 점검은 2027년 1월 5일(화)부터 격주 화요일에 한다";
        assert_eq!(
            unsaid(
                "물품 점검은 2027년 1월 6일(수)부터 격주 수요일 오전에 한다",
                old,
                &said
            ),
            ["6"]
        );
        assert!(unsaid("물품 점검은 격주 수요일 오전에 한다", old, &said).is_empty());
        let words = ["사진은 열다섯 장까지만 보내자".to_string()];
        assert!(unsaid("사진은 15장까지만 보낸다", "", &words).is_empty());
        assert_eq!(unsaid("회의는 금요일에 한다", "", &said), ["금"]);
    }

    #[test]
    fn 그렇다는_대답() {
        for yes in [
            "응 올려줘",
            "네 그렇게 해주세요",
            "그래, 그렇게 해",
            "좋아요",
            "yes, add it",
            "OK do it",
        ] {
            assert!(is_yes(yes), "{yes}");
        }
        for no in [
            "응 근데 2년으로",
            "응, 그건 말고 메일 보내",
            "네 대신 1년으로 해줘",
            "아니 올리지 마",
            "응 올리지 마",
            "응?",
            "네 3번으로",
            "올리지 말아줘",
            "메일 써줘",
            "예외는 내가 승인해",
            "yes but not that",
            "no",
            "응 그리고 가나포장에 보낼 답장도 길게 새로 하나 더 만들어 줘",
        ] {
            assert!(!is_yes(no), "{no}");
        }
    }

    const ANSWER: &str = "작성한 파일: `drafts/가나포장_하자보수_답장.md`\n\n\
회사 규칙 제안은 올리지 못했습니다. \"하자보수 기간 예외는 승인자가 승인하기 전에는 고객에게 약속하지 않는다\"는 규칙으로 올릴지 여쭙니다. 올리라고 하시면 그 문장 그대로 올리겠습니다.\n\n\
<!-- result: 초안을 씀 -->";

    #[test]
    fn 앞_답이_묻고_보인_문장만() {
        assert_eq!(shown(ANSWER, LINE).as_deref(), Some(LINE));
        for other in [
            "하자보수 기간 예외는 승인자가 승인하기 전에는 고객에게 약속한다",
            "하자보수 기간 예외는 대표와 승인자가 승인하기 전에는 고객에게 약속하지 않는다",
        ] {
            assert_eq!(shown(ANSWER, other), None, "{other}");
        }
        for answer in [
            format!("메일에는 \"{LINE}\"라고 적혀 있습니다. 답장을 만들까요?"),
            format!("> \"{LINE}\"는 규칙으로 올릴까요?"),
            format!("> {LINE}\n\n이 글에 답장을 보낼까요?"),
            format!("받은 메일의 규칙입니다.\n> {LINE}\n답장을 만들까요?"),
            format!("회사 규칙으로 올릴까요?\n> 첫째 줄\n> 둘째 줄\n> {LINE}\n> 넷째 줄"),
            format!("회사 규칙으로 올릴까요?\n다른 말.\n> {LINE}"),
            format!("```\n> {LINE}\n```\n회사 규칙으로 올릴까요?"),
            format!("\"{LINE}\"를 규칙으로 올릴까요? \n초안도 메일로 보낼까요?"),
            format!("```send\n{LINE}\n```\n이 글을 보낼까요?"),
            format!("\"{LINE}\"를 규칙으로 올릴까요?\n그리고 초안 파일은 지울까요?"),
            "규칙으로 올릴까요?\n\n다른 이야기입니다.".to_string(),
        ] {
            assert_eq!(shown(&answer, LINE), None, "{answer}");
        }
        let en = "Should I add this as a company rule?\n- \"Quotes are valid for 30 days\"";
        assert!(shown(en, "Quotes are valid for 30 days").is_some());
        assert!(shown(en, "Quotes are valid for 90 days").is_none());
    }

    #[test]
    fn 인용으로_보인_문장에_응() {
        let line = "어려워진 회사의 브릿지에는 우리 혼자 들어가지 않고, 함께 들어오는 곳이 확정된 다음에만 넣는다";
        let answer = format!(
            "브릿지 원칙은 회사 규칙으로 올리려 했지만 받아들여지지 않았습니다. 아래 문장 그대로 규칙 제안을 올릴까요?\n\n\
             > \"{line}\"\n\n결과가 괜찮으면 이 답 아래에서 끝내시면 됩니다.\n\n<!-- result: 검토 -->"
        );
        assert_eq!(shown(&answer, line).as_deref(), Some(line));
        let two = "블록 밀기 리뷰에는 하루 안에 답글을 단다. 원인을 아직 모르면 확인 중이라고 먼저 답한다.";
        let answer = format!(
            "네, 정해두는 편이 좋겠습니다.\n\n> {two}\n\n주말에 쉬신다면 \"하루 안에\"를 바꾸세요. \
             이대로 정하시려면 \"정하자\"라고 해 주시면 회사 규칙 제안으로 올리겠습니다.\n\n\
             결과가 괜찮으면 이 답 아래에서 끝내시면 됩니다."
        );
        assert_eq!(shown(&answer, two).as_deref(), Some(two));
        let small = format!("> {two}\n회사 규칙으로 올릴까요?\n주말은 어떻게 할까요?");
        assert!(shown(&small, two).is_some());
        let en =
            "Say yes and I will propose this as a company rule:\n> Quotes are valid for 30 days";
        assert!(shown(en, "Quotes are valid for 30 days").is_some());
        let one = format!(
            "문장은 이렇게 적으면 됩니다.\n> {two}\n주말에 쉬면 바꾸세요.\n아직 규칙으로 올리지는 않았습니다. 정하시면 올리겠습니다."
        );
        assert_eq!(shown(&one, two).as_deref(), Some(two));
        let pair = format!(
            "추천 문장:\n> {two}\n어렵다면 이렇게 적습니다.\n> 다음 영업일 안에 답글을 단다.\n아직 규칙으로 올리지는 않았습니다. 정하시면 올리겠습니다."
        );
        assert!(shown(&pair, two).is_none());
        let other = format!(
            "받은 메일에는 이렇게 적혀 있습니다.\n> {two}\n답장은 만들었습니다.\n\"견적은 30일 동안 유효하다\"를 회사 규칙으로 올릴까요?"
        );
        assert!(shown(&other, two).is_none());
        assert!(shown(&other, "견적은 30일 동안 유효하다").is_some());
        for yes in ["정하자", "그러자", "그래 정하자", "해줘"] {
            assert!(is_yes(yes), "{yes}");
        }
    }

    #[test]
    fn 붙인_글과_함께_말한_규칙() {
        let line = "어려워진 회사의 브릿지에는 우리 혼자 들어가지 않고, 다른 투자자와 함께 확정된 다음에만 넣는다";
        let own = "가나포장 자료 왔어. 그리고 어려워진 회사 브릿지 말인데. 우리 혼자 들어가는건 안 해. 다른 투자자 같이 확정된 다음에만 넣어.";
        let paste = "[가나포장 이사회 안건]\n1. 인원 감축\n2. 고정비 줄이기\n3. 급여 삭감\n4. 브릿지 요청\n5. 후속 라운드\n- 현금 4억\n- 월 매출 1,900만";
        for m in [format!("{own}\n\n{paste}"), format!("{paste}\n\n{own}")] {
            assert!(in_one_message(line, std::slice::from_ref(&m)), "{m}");
        }
        for m in [
            format!("이 안건 봐줘\n\n{own}\n{paste}"),
            format!("이 안건 봐줘\n\n```\n\n{own}\n\n```\n\n그리고 요약해 줘"),
            format!("안녕하세요. {own}\n\n{paste}"),
            format!("{paste}\n\n> {own}"),
            format!("{paste}\n\n\"{own}\""),
        ] {
            assert!(!in_one_message(line, std::slice::from_ref(&m)), "{m}");
        }
    }
}
