use super::*;
use crate::report::{self, Inputs};

fn english_repo(name: &str) -> (Temp, PathBuf) {
    let (t, root) = fake_repo(name);
    std::fs::remove_file(root.join(crate::paths::native(TEMPLATE_PATH))).unwrap();
    let rec = root.join(crate::paths::native(crate::lang::REPO_RECORD));
    std::fs::create_dir_all(rec.parent().unwrap()).unwrap();
    std::fs::write(&rec, "{\"lang\": \"en\"}\n").unwrap();
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "lang en"]);
    (t, root)
}

fn card_text(root: &Path, c: &Card) -> String {
    std::fs::read_to_string(root.join(&c.file))
        .unwrap()
        .replace("\r\n", "\n")
}

#[test]
fn 상태_낱말은_한국어와_영어를_모두_읽고_데이터_이름은_그대로다() {
    for (ko, en, s) in [
        ("대기", "waiting", State::Waiting),
        ("진행", "doing", State::Doing),
        ("검토", "review", State::Review),
        ("막힘", "blocked", State::Blocked),
        ("완료", "done", State::Done),
        ("취소", "canceled", State::Cancelled),
        ("종료", "ended", State::Ended),
    ] {
        assert_eq!(State::parse(ko), Some(s));
        assert_eq!(State::parse(en), Some(s));
        assert_eq!(State::parse(&en.to_uppercase()), Some(s));
        assert_eq!(s.as_str(), ko);
        assert_eq!(s.word(Lang::Ko), ko);
        assert_eq!(s.word(Lang::En), en);
    }
    assert_eq!(State::parse("cancelled"), Some(State::Cancelled));
    assert_eq!(State::parse("finished"), None);
    let w = Who::parse("Node 7").unwrap();
    assert_eq!(w, Who::Node(7));
    assert_eq!(w.label(), "노드 7");
    assert_eq!(w.label_in(Lang::En), "node 7");
}

#[test]
fn 영어_저장소의_카드는_영어로_적고_다시_읽어_보고가_맞는다() {
    let (_t, root) = english_repo("영어 저장소");
    let b = Board::new(&root);
    assert_eq!(b.lang(), Lang::En);
    b.create(&new_card("Fix the order page", &["a", "b"]), TODAY)
        .unwrap();
    let c = b.get(1).unwrap();
    assert_eq!(c.state, Some(State::Waiting));
    let text = card_text(&root, &c);
    for want in [
        "# 001 Fix the order page\n",
        "- Service / feature: 결제\n",
        "- Requested by: 대표\n",
        "- Status: waiting (",
        "- Role: 개발\n",
        "## Done when\n",
        "- [ ] a\n",
        "## Log\n",
        "- 2026-12-13: Created. Requested by 대표.\n",
    ] {
        assert!(text.contains(want), "{want}: {text}");
    }
    assert!(
        !text
            .chars()
            .any(|c| ('가'..='힣').contains(&c) && !"결제대표개발".contains(c)),
        "{text}"
    );

    b.move_card(1, &mv_by("doing", "node 7"), TODAY, &lineage)
        .unwrap();
    b.check(1, 1, true, TODAY).unwrap();
    b.check(1, 2, true, TODAY).unwrap();
    b.move_card(1, &mv_by("검토", "노드 7"), TODAY, &lineage)
        .unwrap();
    b.move_card(1, &mv_by("Done", "node 9"), TODAY, &lineage)
        .unwrap();

    let c = b.get(1).unwrap();
    assert_eq!(c.state, Some(State::Done));
    assert_eq!(c.workers, ["노드 7"]);
    assert!(c.conditions.iter().all(|k| k.checked), "{:?}", c.conditions);
    assert!(c.warnings.is_empty(), "{:?}", c.warnings);
    let text = card_text(&root, &c);
    for want in [
        "- Status: done (",
        "- Worked by: node 7\n",
        "- [x] a\n",
        "- 2026-12-13: Status waiting → doing. Worked by node 7.\n",
        "- 2026-12-13: Status doing → review. Worked by node 7.\n",
        "- 2026-12-13: Status review → done.",
    ] {
        assert!(text.contains(want), "{want}: {text}");
    }
    assert!(
        !text.contains("상태") && !text.contains("작업한 쪽"),
        "{text}"
    );

    let events = report::log_events(&c.log);
    let got: Vec<_> = events.iter().map(|e| (e.from, e.to)).collect();
    assert_eq!(
        got,
        [
            (None, State::Waiting),
            (Some(State::Waiting), State::Doing),
            (Some(State::Doing), State::Review),
            (Some(State::Review), State::Done),
        ]
    );
    let r = report::build(Inputs {
        since: "2026-12-07".into(),
        until: "2026-12-13".into(),
        service: None,
        cards: vec![c],
        problems: Vec::new(),
        worktrees: Vec::new(),
        parents: std::collections::HashMap::new(),
        ledger: Vec::new(),
    });
    let g = &r.services[0];
    assert_eq!(g.cards, 1);
    assert_eq!(g.counts.done, 1);
    assert_eq!(g.moves.len(), 4);
    assert_eq!(g.moved_cards, 1);
    assert_eq!(g.conditions_passed, 1);
    assert!(g.unlogged.is_empty(), "{:?}", g.unlogged);
}

#[test]
fn 영어_저장소의_막힘은_기다리는_것을_영어_표시로_적는다() {
    let (_t, root) = english_repo("영어 막힘");
    let b = Board::new(&root);
    b.create(&new_card("Blocked one", &["a"]), TODAY).unwrap();
    b.move_card(
        1,
        &Move {
            waiting: Some("the vendor".into()),
            ..mv("blocked")
        },
        TODAY,
        &lineage,
    )
    .unwrap();
    let c = b.get(1).unwrap();
    assert_eq!(c.state, Some(State::Blocked));
    let last = c.log.last().unwrap();
    assert!(
        last.ends_with("Status waiting → blocked. Waiting for: the vendor."),
        "{last}"
    );
    let e = report::log_events(&c.log);
    assert_eq!(e.last().unwrap().waiting.as_deref(), Some("the vendor"));
    b.move_card(1, &mv("waiting"), TODAY, &lineage).unwrap();
    let e = b
        .move_card(
            1,
            &Move {
                waiting: Some("y".into()),
                reason: Some("x Waiting for: y".into()),
                ..mv("blocked")
            },
            TODAY,
            &lineage,
        )
        .unwrap_err();
    assert!(e.contains("Waiting for:"), "{e}");
}

#[test]
fn 기록_줄은_두_말을_모두_읽는다() {
    let ko = report::parse_log_line("- 2026-12-13: 상태 진행 → 막힘. 기다림: 법무 검토.").unwrap();
    let en = report::parse_log_line("- 2026-12-13: Status doing → blocked. Waiting for: legal.")
        .unwrap();
    assert_eq!((ko.from, ko.to), (Some(State::Doing), State::Blocked));
    assert_eq!((en.from, en.to), (Some(State::Doing), State::Blocked));
    assert_eq!(ko.waiting.as_deref(), Some("법무 검토"));
    assert_eq!(en.waiting.as_deref(), Some("legal"));
    let made = report::parse_log_line("- 2026-12-13: Created. Requested by 김.").unwrap();
    assert_eq!((made.from, made.to), (None, State::Waiting));
    let mixed = report::parse_log_line("- 2026-12-13: Status 진행 → review.").unwrap();
    assert_eq!((mixed.from, mixed.to), (Some(State::Doing), State::Review));
}

#[test]
fn 같은_칸을_두_말로_적은_카드는_알리고_가리는_일을_거절한다() {
    let (_t, root) = fake_repo("두 말 칸");
    let b = Board::new(&root);
    b.create(&new_card("두 말", &["가"]), TODAY).unwrap();
    b.move_card(1, &mv_by("진행", "노드 3"), TODAY, &lineage)
        .unwrap();
    let c = b.get(1).unwrap();
    let path = root.join(&c.file);
    let before = std::fs::read_to_string(&path).unwrap();

    for (line, name) in [
        ("- Worked by: 노드 9", "작업한 쪽"),
        ("- Review session: 노드 9", "검토 세션"),
    ] {
        let mut text = before.clone();
        let at = text.find("- 작업한 쪽:").unwrap();
        text.insert_str(at, &format!("{line}\n"));
        if name == "검토 세션" {
            text.insert_str(at, "- 검토 세션: 노드 12\n");
        }
        std::fs::write(&path, &text).unwrap();

        let c = b.get(1).unwrap();
        assert!(
            c.warnings
                .iter()
                .any(|w| w.contains(name) && w.contains("둘 이상")),
            "{:?}",
            c.warnings
        );
        if name == "작업한 쪽" {
            assert_eq!(c.workers, ["노드 9"]);
        } else {
            assert_eq!(c.reviewers, [12]);
        }
        let e = b.check(1, 1, true, TODAY).unwrap_err();
        assert!(e.contains(name) && e.contains("두 말"), "{e}");
        let e = b
            .move_card(1, &mv_by("검토", "노드 3"), TODAY, &lineage)
            .unwrap_err();
        assert!(e.contains("두 말"), "{e}");
        assert!(b.link_review(1, 20, "x", TODAY).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    }
}
