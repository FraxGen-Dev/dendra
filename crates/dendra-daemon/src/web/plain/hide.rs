pub(super) fn line(s: &str) -> String {
    let mut t = commit_hash(s);
    t = super::word(&t, "Committed", "Saved");
    t = one_file(&t);
    t = kept(&t);
    t = created(&t);
    t = recreated(&t);
    t = removed(&t);
    t = review_opened_en(&t);
    confirmed(&t)
}

fn commit_hash(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut said = false;
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        if rest.starts_with(". ") {
            said = false;
        } else if rest.starts_with("커밋") || rest.starts_with("ommit") {
            said = true;
        } else if said && rest.starts_with('(') {
            let hex = rest[1..]
                .bytes()
                .take(41)
                .take_while(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
                .count();
            if (7..=40).contains(&hex) && rest[1 + hex..].starts_with(')') {
                if out.ends_with(' ') {
                    out.pop();
                }
                i += hex + 2;
                continue;
            }
        }
        let c = rest.chars().next().unwrap_or_default();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

fn one_file(s: &str) -> String {
    let key = "1 result files";
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find(key) {
        let before = rest[..i].chars().last().or_else(|| out.chars().last());
        out.push_str(&rest[..i]);
        if before.is_some_and(|c| c.is_ascii_digit()) {
            out.push_str(key);
        } else {
            out.push_str("1 result file");
        }
        rest = &rest[i + key.len()..];
    }
    out.push_str(rest);
    out
}

fn path_end(s: &str, from: usize) -> (usize, usize) {
    match s[from..].find(". ") {
        Some(i) => (from + i, from + i + 2),
        None => {
            let end = s.trim_end().len();
            let end = if s[..end].ends_with('.') {
                end - 1
            } else {
                end
            };
            (end.max(from), s.len())
        }
    }
}

fn kept(s: &str) -> String {
    for (head, en) in [
        ("worktree를 지우지 않고 남겼다: ", false),
        ("Kept the worktree without deleting it: ", true),
    ] {
        let Some(at) = s.find(head) else { continue };
        let (_, next) = path_end(s, at + head.len());
        let rest = &s[next..];
        let (said, used) = if en {
            kept_why_en(rest)
        } else {
            kept_why(rest)
        };
        let lead = if en {
            "Kept the working copy."
        } else {
            "작업 사본은 남겨 두었다."
        };
        let tail = &rest[used..];
        let mut out = format!("{}{lead}", &s[..at]);
        for part in [said.as_str(), tail.trim_start()] {
            if !part.is_empty() {
                out.push(' ');
                out.push_str(part);
            }
        }
        return out;
    }
    s.to_string()
}

fn kept_why(rest: &str) -> (String, usize) {
    const MERGE: [&str; 2] = [
        "\"회사 자료에 넣기\"로 넣는다.",
        "합칠지는 승인을 받아 정한다(Dendra는 합치지 않는다).",
    ];
    if rest.starts_with("브랜치 ") && rest.contains("에 없는 커밋 ") {
        let used = MERGE
            .iter()
            .find_map(|m| rest.find(m).map(|i| i + m.len()))
            .unwrap_or_else(|| sentence_len(rest));
        return (
            "아직 원본 폴더에 들어가지 않은 바뀜이 있다. 끝낸 카드는 \"회사 자료에 넣기\"로 넣는다.".into(),
            used,
        );
    }
    let busy = "이 worktree에서 턴이 진행 중이다.";
    if rest.starts_with(busy) {
        return (
            "에이전트가 아직 이 작업 사본에서 일하는 중이다.".into(),
            busy.len(),
        );
    }
    if rest.starts_with("커밋하지 않은 변경 ") {
        return ("아직 저장하지 않은 바뀜이 있다.".into(), sentence_len(rest));
    }
    (String::new(), 0)
}

fn kept_why_en(rest: &str) -> (String, usize) {
    const MERGE: [&str; 2] = [
        "with \"Put into our files\" on the screen.",
        "Whether to merge is decided with approval (Dendra does not merge).",
    ];
    if rest.starts_with("Branch ") && rest.contains(" not in parent branch ") {
        let used = MERGE
            .iter()
            .find_map(|m| rest.find(m).map(|i| i + m.len()))
            .unwrap_or_else(|| sentence_len(rest));
        return (
            "It has changes not yet in the original folder. For a finished card use \"Put into our files\"."
                .into(),
            used,
        );
    }
    let busy = "A turn is in progress in this worktree.";
    if rest.starts_with(busy) {
        return ("The agent is still working in it.".into(), busy.len());
    }
    if rest.starts_with("There are ") && rest.contains(" uncommitted changes") {
        return ("It has changes not saved yet.".into(), sentence_len(rest));
    }
    (String::new(), 0)
}

fn sentence_len(s: &str) -> usize {
    s.find(". ").map_or(s.len(), |i| i + 1)
}

fn created(s: &str) -> String {
    let t = super::sentence(
        s,
        "worktree를 만들었다: ",
        &[". 브랜치 ", ")."],
        |_| "이 카드의 작업 사본을 만들었다(원본은 그대로 둔다).".into(),
    );
    super::sentence(&t, "Created worktree: ", &[". Branch ", ")."], |_| {
        "Created a working copy for this card (the original stays as it is).".into()
    })
}

fn recreated(s: &str) -> String {
    let t = super::sentence(
        s,
        "worktree 폴더가 없어(손으로 지운 것으로 본다) 브랜치 ",
        &[
            "에서 다시 만들었다: ",
            ". 브랜치에 커밋한 것은 남아 있고, 커밋하지 않았던 변경은 폴더와 함께 없어졌다.",
        ],
        |_| {
            "작업 사본 폴더가 없어 다시 만들었다. 저장해 둔 것은 남아 있고, 저장하지 않았던 변경은 없어졌다."
                .into()
        },
    );
    super::sentence(
        &t,
        "The worktree folder was missing (treated as deleted by hand), so it was created again from branch ",
        &[": ", ". Commits on the branch remain"],
        |_| {
            "The working copy folder was missing, so it was created again. Saved work remains"
                .into()
        },
    )
}

fn removed(s: &str) -> String {
    let mut t = s.to_string();
    for (head, to) in [
        ("worktree를 지웠다: ", "작업 사본을 지웠다."),
        ("Deleted the worktree: ", "Deleted the working copy."),
    ] {
        if let Some(at) = t.find(head) {
            let (end, next) = path_end(&t, at + head.len());
            let gap = if next > end + 1 { " " } else { "" };
            t = format!("{}{to}{gap}{}", &t[..at], &t[next..]);
        }
    }
    t
}

fn review_opened_en(s: &str) -> String {
    let key = ". It is a new session, not forked from the work session. Work folder: ";
    let Some(at) = s.find("Opened review session ") else {
        return s.to_string();
    };
    match s[at..].find(key) {
        Some(_) => format!(
            "{}Opened the review chat. It started fresh, apart from the work chat.",
            &s[..at]
        ),
        None => s.to_string(),
    }
}

fn confirmed(s: &str) -> String {
    let t = super::sentence(s, "완료. 확인: ", &["(작업한 쪽 ", ")."], |v| {
        format!(
            "완료. {}{} 확인했다({}의 작업).",
            v[0],
            subject_particle(v[0]),
            v[1]
        )
    });
    super::sentence(&t, "done. Confirmed: ", &[" (worked by ", ")."], |v| {
        format!("done. {} confirmed it (work done by {}).", v[0], v[1])
    })
}

fn subject_particle(name: &str) -> &'static str {
    match name.trim_end().chars().last() {
        Some(c @ '\u{AC00}'..='\u{D7A3}') => {
            if (c as u32 - 0xAC00).is_multiple_of(28) {
                "가"
            } else {
                "이"
            }
        }
        Some('2' | '4' | '5' | '9') => "가",
        Some('0' | '1' | '3' | '6' | '7' | '8') => "이",
        _ => "이(가)",
    }
}

#[cfg(test)]
mod tests {
    use super::super::line as web_line;

    #[test]
    fn 웹의_완료_알림과_기록에서_해시와_경로와_git_말을_뺀다() {
        let cases = [
            (
                "Committed 1 result files of card 001 (d6b0647): drafts/refund-replies.md",
                "Saved 1 result file of card 001: drafts/refund-replies.md",
            ),
            (
                "- 2026-12-19: Committed 1 result files (d6b0647): drafts/refund-replies.md",
                "- 2026-12-19: Saved 1 result file: drafts/refund-replies.md",
            ),
            (
                "Committed the result file of card 001 (d6b0647): drafts/refund-replies.md",
                "Saved the result file of card 001: drafts/refund-replies.md",
            ),
            (
                "- 2026-12-19: Committed 2 result files (0123abc4f): a.md, b.md",
                "- 2026-12-19: Saved 2 result files: a.md, b.md",
            ),
            (
                "- 2026-12-19: 결과 파일 1개를 커밋했다(3a92742): 안내문.md",
                "- 2026-12-19: 결과 파일 1개를 기록했다: 안내문.md",
            ),
            (
                "카드 001의 결과 파일을 커밋했습니다(ae9f6cd): drafts/견적문의-답장-초안.md",
                "카드 001의 결과 파일을 기록했습니다: drafts/견적문의-답장-초안.md",
            ),
            (
                r"Card 001: Kept the worktree without deleting it: C:\DendraDemo\r4\en software\v1\data\worktrees\scheduler\001-Fix-dates-show-the-w. Branch dendra/001-fix-dates-show-the-wrong-month has 1 commits not in parent branch main. Whether to merge is decided with approval (Dendra does not merge). Merge or discard, then clean up with `dndr card cleanup <number>`.",
                "Card 001: Kept the working copy. It has changes not yet in the original folder. For a finished card use \"Put into our files\".",
            ),
            (
                r"- 2026-12-19: worktree를 지우지 않고 남겼다: C:\데이터 폴더\worktrees\예약 웹\001-날짜. 브랜치 dendra/001-날짜에 부모 브랜치 main에 없는 커밋 1개가 있다. 합칠지는 승인을 받아 정한다(Dendra는 합치지 않는다). 합치거나 버린 뒤 `dndr card cleanup <번호>`로 정리한다.",
                "- 2026-12-19: 작업 사본은 남겨 두었다. 아직 원본 폴더에 들어가지 않은 바뀜이 있다. 끝낸 카드는 \"회사 자료에 넣기\"로 넣는다.",
            ),
            (
                r"- 2026-12-19: worktree를 지우지 않고 남겼다: C:\데이터 폴더\worktrees\앱-가. 이 worktree에서 턴이 진행 중이다. 턴이 끝난 뒤 `dndr card cleanup 1`으로 정리한다.",
                "- 2026-12-19: 작업 사본은 남겨 두었다. 에이전트가 아직 이 작업 사본에서 일하는 중이다.",
            ),
            (
                r"Kept the worktree without deleting it: D:\사본 (1)\002. There are 2 uncommitted changes: a.md, b.md.",
                "Kept the working copy. It has changes not saved yet.",
            ),
            (
                r"worktree를 지우지 않고 남겼다: C:\w\002. 하위 모듈 1개가 있다.",
                "작업 사본은 남겨 두었다. 하위 모듈 1개가 있다.",
            ),
            (
                r"- 2026-12-19: Opened card session node 2. Recorded it in Worked by. Created worktree: C:\DendraDemo\r4\en-software\v1\data\worktrees\scheduler\001-Fix. Branch dendra/001-fix (parent main).",
                "- 2026-12-19: Opened the agent chat. Recorded it as the worker. Created a working copy for this card (the original stays as it is).",
            ),
            (
                r"- 2026-12-14: 상태 대기 → 진행. 카드 노드 3을(를) 이었다. worktree를 만들었다: C:\데이터 폴더\worktrees\주문 앱\002. 브랜치 dendra/002(부모 main).",
                "- 2026-12-14: 상태 대기 → 진행. 에이전트 대화 자리를 붙였다. 이 카드의 작업 사본을 만들었다(원본은 그대로 둔다).",
            ),
            (
                r"Card 002: Deleted the worktree: C:\데이터\worktrees\002. Also deleted branch dendra/002.",
                "Card 002: Deleted the working copy. Also deleted work track dendra/002.",
            ),
            (r"worktree를 지웠다: C:\w\002.", "작업 사본을 지웠다."),
            (
                r"- 2026-12-19: Opened review session node 2. It is a new session, not forked from the work session. Work folder: C:\DendraDemo\r4\en-shop\v1\company. Role: Secretary(member (base role), roles/secretary/role.md) (read only).",
                "- 2026-12-19: Opened the review chat. It started fresh, apart from the work chat.",
            ),
        ];
        for (from, to) in cases {
            assert_eq!(web_line(from), to, "{from}");
        }
        for (from, _) in cases {
            let l = web_line(from);
            for gone in [
                "d6b0647",
                "3a92742",
                "ae9f6cd",
                "DendraDemo",
                "데이터",
                "dndr",
                " saves",
                "track main",
                "1 result files",
                "worktree",
                "merge",
                "합치",
            ] {
                assert!(!l.contains(gone), "{gone}: {l}");
            }
        }
        assert_eq!(
            web_line("주문(1234567)을 확인했다. 커밋 없음"),
            "주문(1234567)을 확인했다. 기록 없음"
        );
        assert_eq!(
            web_line("Order (1234567) shipped."),
            "Order (1234567) shipped."
        );
        assert_eq!(web_line("11 result files"), "11 result files");
        assert_eq!(
            super::commit_hash("커밋했다(abc1234) 또 (def5678). 주문(1234567)"),
            "커밋했다 또. 주문(1234567)"
        );
        let long = format!("committed {}", "(".repeat(200_000));
        let t0 = std::time::Instant::now();
        assert_eq!(super::commit_hash(&long), long);
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(2),
            "{:?}",
            t0.elapsed()
        );
    }

    #[test]
    fn 완료_확인은_누가_확인했고_누가_작업했는지_읽힌다() {
        let cases = [
            (
                "- 2026-12-19: 상태 검토 → 완료. 확인: 정민준(작업한 쪽 노드 1).",
                "- 2026-12-19: 상태 검토 → 완료. 정민준이 확인했다(에이전트 대화 1의 작업).",
            ),
            (
                "- 2026-12-19: 상태 검토 → 완료. 확인: 김지은 실장(작업한 쪽 노드 1, 노드 4).",
                "- 2026-12-19: 상태 검토 → 완료. 김지은 실장이 확인했다(에이전트 대화 1, 에이전트 대화 4의 작업).",
            ),
            (
                "- 2026-12-19: 상태 검토 → 완료. 확인: 박 대표(작업한 쪽 노드 1).",
                "- 2026-12-19: 상태 검토 → 완료. 박 대표가 확인했다(에이전트 대화 1의 작업).",
            ),
            (
                "- 2026-12-19: 상태 검토 → 완료. 확인: 노드 3(작업한 쪽 노드 1).",
                "- 2026-12-19: 상태 검토 → 완료. 에이전트 대화 3이 확인했다(에이전트 대화 1의 작업).",
            ),
            (
                "- 2026-12-19: Status review → done. Confirmed: Mina Park (worked by node 1).",
                "- 2026-12-19: Status review → done. Mina Park confirmed it (work done by agent chat 1).",
            ),
        ];
        for (from, to) in cases {
            assert_eq!(web_line(from), to, "{from}");
        }
    }
}
