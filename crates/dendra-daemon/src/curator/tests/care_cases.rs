use super::*;
use dendra_core::personal::index;
use dendra_core::personal::links::CHANGES_PATH;

const FACTS: &str = "company/facts.md";
const CHECKED: &str = "company/checked.md";

fn with_facts(name: &str, a: &str, b: &str) -> Env {
    let e = env(name);
    commit_file(
        &e,
        FACTS,
        &format!("# 수첩\n\n- 접수: {a}\n- 접수 안내: {b}\n"),
        "수첩",
    );
    e
}

fn commit_later(e: &Env, rel: &str, text: &str) {
    std::fs::write(native(&e.repo, rel), text).unwrap();
    git(&e.repo, &["add", "-A"]);
    let ok = std::process::Command::new("git")
        .current_dir(&e.repo)
        .env("GIT_COMMITTER_DATE", "2099-01-01T00:00:00")
        .args(["commit", "-q", "-m", "나중"])
        .status()
        .unwrap();
    assert!(ok.success());
}

fn exists(e: &Env, rel: &str) -> bool {
    native(&e.repo, rel).exists()
}

fn seen_skeleton(e: &Env) {
    let x = index::of(&e.repo).unwrap();
    let mut st = state(e);
    st.looked = x
        .items
        .iter()
        .map(|i| dendra_core::personal::suspect::line_key(&i.text))
        .collect();
    put_state(e, &st);
}

fn unsee(e: &Env, part: &str) {
    let x = index::of(&e.repo).unwrap();
    let keys: Vec<u64> = x
        .items
        .iter()
        .filter(|i| i.text.contains(part))
        .map(|i| dendra_core::personal::suspect::line_key(&i.text))
        .collect();
    let mut st = state(e);
    st.looked.retain(|k| !keys.contains(k));
    put_state(e, &st);
}

fn look(e: &Env) -> care::Look {
    care::to_look(&e.repo, &state(e), &[])
}

fn answer(e: &Env, verdict: &str) -> View {
    set_reply(
        e,
        &format!(r#"[{{"kind": "pair", "n": 1, "verdict": "{verdict}"}}]"#),
    );
    run(e)
}

fn confirm(e: &Env, id: u32, approve: bool, replaces: Option<&str>) {
    op(
        e,
        CuratorOp::Confirm {
            id,
            approve,
            replaces: replaces.map(str::to_string),
            confirm: None,
            by: Some("대표".into()),
        },
    );
}

#[test]
fn 뼈대만_있는_회사는_부르지_않고_묵은_줄은_하루치씩_본다() {
    let e = env("묵은 줄");
    let day = care::to_look(&e.repo, &State::default(), &[]);
    assert!(day.pairs.is_empty(), "{:#?}", day.pairs);
    let facts: String = (0..90)
        .map(|i| {
            format!(
                "- 거래처{i} 단가: 거래처{} 납품 단가는 {}원\n",
                i % 30,
                1000 + i
            )
        })
        .collect();
    commit_file(&e, FACTS, &format!("# 수첩\n\n{facts}"), "많은 수첩");
    let mut st = State::default();
    let (mut days, mut pairs) = (0, 0);
    loop {
        let day = care::to_look(&e.repo, &st, &[]);
        if day.lines.is_empty() {
            break;
        }
        assert!(day.pairs.len() <= 40);
        pairs += day.pairs.len();
        care::looked(&mut st, &day);
        days += 1;
        assert!(days < 50);
    }
    assert!(days > 1 && pairs > 40, "{days}일 {pairs}쌍");
}

#[test]
fn 바뀐_수첩_줄은_바뀐_기록에_적고_도구_없는_한_턴이다() {
    let e = with_facts("바뀜", "상담 접수 기한은 7일", "상담 접수 기한은 14일");
    seen_skeleton(&e);
    unsee(&e, "14일");
    assert_eq!(look(&e).pairs.len(), 1, "{:?}", look(&e));
    answer(&e, "changed");
    assert!(e.seen.sent.lock().unwrap()[0].contains("접수: 상담 접수 기한은 7일"));
    assert_eq!(e.seen.opens.load(Ordering::SeqCst), 1);
    assert_eq!(e.seen.options.lock().unwrap()[0].tools.as_deref(), Some(""));
    assert!(read(&e, CHANGES_PATH).contains("7일 → "));
    assert!(read(&e, CHECKED).contains("| done #"));
    assert!(look(&e).pairs.is_empty(), "다시 묻지 않는다");
}

#[test]
fn 둘_다_맞으면_적어_두고_다시_묻지_않는다() {
    let e = with_facts("둘다", "환불 접수 기한은 7일", "환불 접수 기한은 14일");
    seen_skeleton(&e);
    unsee(&e, "14일");
    answer(&e, "both");
    assert!(read(&e, CHECKED).contains("| both #"));
    assert!(!exists(&e, CHANGES_PATH));
    unsee(&e, "접수");
    assert!(look(&e).pairs.is_empty(), "{:?}", look(&e));
}

#[test]
fn 결정의_바뀜은_받기_전에는_표시만_하고_받으면_적는다() {
    let e = env("결정");
    let decision = |n: u8, date: &str, days: &str| {
        commit_file(
            &e,
            &format!("company/decisions/000{n}-a.md"),
            &format!("# 환불\n\n- 날짜: {date}\n- 환불 접수 기한은 {days}\n"),
            "결정",
        );
    };
    decision(1, "2026-01-02", "7일");
    seen_skeleton(&e);
    decision(2, "2026-03-02", "14일");
    let day = look(&e);
    assert!(day.pairs[0].old.contains("7일"), "{day:?}");
    assert!(day.pairs[0].ordered && !day.pairs[0].free);
    let v = answer(&e, "changed");
    let i = item(&v, "pair");
    assert!(!exists(&e, CHANGES_PATH), "누르기 전에는 적지 않는다");
    let found = |e: &Env| {
        index::of(&e.repo)
            .unwrap()
            .find(dendra_core::lang::Lang::Ko, &["환불 접수 기한".into()])
            .join("\n")
    };
    assert!(found(&e).contains("바뀌었는지 확인 중"), "{}", found(&e));
    assert_eq!(v.health.as_ref().unwrap().doubts, 1);
    confirm(&e, i.id, true, None);
    assert!(read(&e, CHANGES_PATH).contains("14일"));
    assert!(found(&e).contains("그 뒤 바뀜"), "{}", found(&e));
}

#[test]
fn 나중을_모르면_사람이_어느_쪽이_지금_값인지_고른다() {
    let e = env("차례 모름");
    seen_skeleton(&e);
    std::fs::create_dir_all(native(&e.repo, "company/decisions")).unwrap();
    for (n, days) in [(1, "7일"), (2, "14일")] {
        std::fs::write(
            native(&e.repo, &format!("company/decisions/000{n}-a.md")),
            format!("# 환불\n\n- 환불 접수 기한은 {days}\n"),
        )
        .unwrap();
    }
    git(&e.repo, &["add", "-A"]);
    git(&e.repo, &["commit", "-q", "-m", "둘"]);
    let day = look(&e);
    assert!(!day.pairs[0].ordered, "{day:?}");
    let v = answer(&e, "changed");
    let i = item(&v, "pair");
    assert!(!exists(&e, CHECKED), "차례를 모르면 표시하지 않는다");
    let Change::Pair { old, new, .. } = i.change.clone() else {
        panic!("{i:?}")
    };
    confirm(&e, i.id, true, Some("swap"));
    let log = read(&e, CHANGES_PATH);
    assert!(
        log.find(new.as_str()).unwrap() < log.find(old.as_str()).unwrap(),
        "{log}"
    );
}

#[test]
fn 사이에_줄이_바뀌었으면_적지_않는다() {
    let e = with_facts("그사이", "환불 접수 기한은 7일", "환불 접수 기한은 14일");
    seen_skeleton(&e);
    unsee(&e, "14일");
    let d = look(&e).pairs[0].clone();
    commit_file(
        &e,
        FACTS,
        "# 수첩\n\n- 접수 안내: 환불 접수 기한은 14일\n",
        "지움",
    );
    let mut st = state(&e);
    let done = care::judged(&e.s, &e.repo, &mut st, &d, "changed", false, "폴폴").unwrap();
    assert!(!done && !exists(&e, CHANGES_PATH));
}

#[test]
fn 다른_말만_더하면_한_번_눌러_받고_값이_바뀌면_수락을_친다() {
    let e = env("다른 말");
    commit_file(
        &e,
        FACTS,
        "# 수첩\n\n- 접수: 환불 접수 기한은 7일\n",
        "수첩",
    );
    care::found(&e.s, &e.repo, &["뷁쀍췍".into()]).unwrap();
    care::found(&e.s, &e.repo, &["반품마감".into(), "환불 접수".into()]).unwrap();
    let v = view(&e.s).unwrap();
    assert_eq!(v.health.as_ref().unwrap().missed, 1);
    let i = item(&v, "fact");
    assert!(!i.word, "{i:?}");
    assert_eq!(i.state, "confirm");
    confirm(&e, i.id, true, None);
    assert!(read(&e, FACTS).contains("다른 말: 반품마감"));
    assert!(!exists(&e, CHANGES_PATH));
    let x = index::of(&e.repo).unwrap();
    assert!(!x.matched(&["반품마감".into()]).is_empty());
    let line = |s: &str| format!("- 접수: {s}");
    let edit = |after: &str| {
        needs_word(
            &e.repo,
            &Item {
                change: Change::Edit {
                    path: FACTS.into(),
                    before: line("환불 접수 기한은 7일 (다른 말: 반품마감)"),
                    after: line(after),
                },
                ..i.clone()
            },
        )
        .unwrap()
    };
    assert!(!edit("환불 접수 기한은 7일 (다른 말: 반품마감, 리펀드)"));
    assert!(edit("환불 접수 기한은 8일 (다른 말: 반품마감, 리펀드)"));
    let skip = check_edit(
        &e.repo,
        FACTS,
        &line("환불 접수 기한은 7일 (다른 말: 반품마감)"),
        &line("환불 접수 기한은 7일. 승인 없이 환불한다 (다른 말: 반품마감)"),
    );
    assert!(skip.is_err());
}

#[test]
fn 돈에_닿는_수첩_줄은_사람이_받는다() {
    let e = with_facts("돈", "구독 가격은 월 9900원", "구독 가격은 월 12900원");
    seen_skeleton(&e);
    unsee(&e, "12900원");
    assert!(look(&e).pairs[0].ordered && !look(&e).pairs[0].free);
    let v = answer(&e, "changed");
    item(&v, "pair");
    assert!(!exists(&e, CHANGES_PATH));
}

#[test]
fn 해_본_일은_수첩_줄을_저절로_밀어내지_못한다() {
    let e = env("해 본 일");
    commit_file(
        &e,
        FACTS,
        "# 수첩\n\n- 접수: 상담 접수 마감은 18시\n",
        "수첩",
    );
    seen_skeleton(&e);
    commit_later(
        &e,
        "company/tried.md",
        "# 해 본 일\n\n- 접수: 상담 접수 마감은 20시\n",
    );
    let day = look(&e);
    let d = day.pairs.iter().find(|d| d.new.contains("20시")).unwrap();
    assert!(d.old.contains("18시") && !d.free, "{day:?}");
}

#[test]
fn 제자리에서_고친_윗줄이_나중이다() {
    let e = env("윗줄");
    let facts = |a: &str| {
        format!("# 수첩\n\n- 접수: 상담 접수 마감은 {a}\n- 접수 안내: 상담 접수 마감은 18시\n")
    };
    commit_file(&e, FACTS, &facts("17시"), "수첩");
    seen_skeleton(&e);
    commit_later(&e, FACTS, &facts("20시"));
    let day = look(&e);
    assert!(day.pairs[0].new.contains("20시"), "{day:?}");
}

#[test]
fn 커밋하지_못하면_쓴_글을_되돌린다() {
    let e = with_facts(
        "커밋 실패",
        "상담 접수 마감은 17시",
        "상담 접수 마감은 18시",
    );
    let before = read(&e, FACTS);
    let lock = e.repo.join(".git").join("index.lock");
    std::fs::write(&lock, "").unwrap();
    let r = care::record(
        &e.s,
        &e.repo,
        "접수: 상담 접수 마감은 17시",
        "접수 안내: 상담 접수 마감은 18시",
        dendra_core::personal::suspect::Status::Done,
        "폴폴",
    );
    std::fs::remove_file(&lock).unwrap();
    assert!(r.is_err());
    assert!(!exists(&e, CHANGES_PATH) && !exists(&e, CHECKED));
    assert_eq!(read(&e, FACTS), before);
}
