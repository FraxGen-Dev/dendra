use super::*;

fn repo(files: &[(&str, &str)]) -> Index {
    Index::new(
        &files
            .iter()
            .map(|(p, t)| (p.to_string(), t.to_string()))
            .collect::<Vec<_>>(),
    )
}

fn change(path: &str, old: &str, new: &str) -> Change {
    Change {
        path: path.into(),
        old: old.into(),
        new: new.into(),
    }
}

fn found(x: &Index, c: &Change) -> Vec<(String, String, Kind, Option<String>)> {
    find(x, c)
        .into_iter()
        .map(|h| {
            let e = &x.entries[h.at];
            (e.path.clone(), e.text().to_string(), h.kind, h.new_raw)
        })
        .collect()
}

fn one<'a>(
    v: &'a [(String, String, Kind, Option<String>)],
    text: &str,
) -> Option<&'a (String, String, Kind, Option<String>)> {
    v.iter().find(|x| x.1.contains(text))
}

const RULE: &str = "company/rules/work.md";

#[test]
fn same_statement_and_same_value_are_certain() {
    let x = repo(&[
        (RULE, "- 환불 기한은 7일이다\n"),
        (
            "services/블록 밀기/done.md",
            "- 환불 기한은 7일이다.\n- [ ] 환불 기한 7일 안내 문구를 넣는다\n",
        ),
        (
            "roles/secretary/role.md",
            "- 환불 문의에는 환불 기한 7일을 먼저 말한다\n",
        ),
    ]);
    let v = found(
        &x,
        &change(RULE, "환불 기한은 7일이다", "환불 기한은 14일이다"),
    );
    assert_eq!(v.len(), 3, "{v:?}");
    assert!(v.iter().all(|x| x.2 == Kind::Certain), "{v:?}");
    assert_eq!(v[0].3.as_deref(), Some("- 환불 기한은 14일이다"));
    assert_eq!(
        one(&v, "안내 문구").unwrap().3.as_deref(),
        Some("- [ ] 환불 기한 14일 안내 문구를 넣는다")
    );
}

#[test]
fn same_value_with_another_subject_is_not_offered() {
    let x = repo(&[(RULE, "- 배송은 7일 안에 보낸다\n- 시험판은 7일 동안 쓴다\n")]);
    assert_eq!(
        found(
            &x,
            &change(RULE, "환불 기한은 7일이다", "환불 기한은 14일이다")
        ),
        vec![]
    );
    let x = repo(&[("company/facts.md", "- 무료 시험 기간: 7일\n")]);
    assert_eq!(
        found(
            &x,
            &change("company/facts.md", "환불 기한: 7일", "환불 기한: 14일")
        ),
        vec![]
    );
}

#[test]
fn number_forms() {
    let x = repo(&[(
        "services/블록 밀기/overview.md",
        "- 광고 제거 가격은 9500원이다\n- 광고 제거 가격 9,500원을 첫 화면에 쓴다\n- 마감일 안내는 마감일 20일까지라고 쓴다\n",
    )]);
    let v = found(
        &x,
        &change(
            "company/facts.md",
            "광고 제거 가격: 9,500원",
            "광고 제거 가격: 12,000원",
        ),
    );
    assert_eq!(
        v.iter().filter(|x| x.2 == Kind::Certain).count(),
        2,
        "{v:?}"
    );
    assert!(
        one(&v, "9500원")
            .unwrap()
            .3
            .as_deref()
            .unwrap()
            .contains("12,000원")
    );
    let v = found(
        &x,
        &change("company/facts.md", "마감일: 20일", "마감일: 25일"),
    );
    assert!(
        one(&v, "20일까지")
            .unwrap()
            .3
            .as_deref()
            .unwrap()
            .contains("25일까지"),
        "{v:?}"
    );
}

#[test]
fn a_negative_rule_is_read_not_changed() {
    let x = repo(&[(RULE, "- 환불 기한 7일이 지나면 환불하지 않는다\n")]);
    let v = found(
        &x,
        &change("company/facts.md", "환불 기한: 7일", "환불 기한: 14일"),
    );
    assert_eq!(v.len(), 1);
    assert_eq!(
        v[0].2,
        Kind::Read,
        "아니라고 말하는 줄은 값이 같아도 읽어 본다: {v:?}"
    );
    let v = found(
        &x,
        &change(RULE, "환불 기한은 7일이다", "환불 기한은 14일이다"),
    );
    assert_eq!(
        v[0].2,
        Kind::Read,
        "부정의 수가 다르면 읽어 봐야 한다: {v:?}"
    );
}

#[test]
fn a_dated_change_is_never_certain_by_value() {
    let x = repo(&[(
        "services/블록 밀기/done.md",
        "- 다라식품 마감일은 25일로 계산한다\n",
    )]);
    let v = found(
        &x,
        &change(
            "company/facts.md",
            "다라식품 마감일: 25일",
            "다라식품 마감일: 25일 (2027년 1월부터 20일)",
        ),
    );
    assert!(v.iter().all(|x| x.2 != Kind::Certain), "{v:?}");
    assert_eq!(v.len(), 1);
}

#[test]
fn past_records_and_closed_cards_are_left_alone() {
    let card =
        "# 002 환불 기한은 7일이다\n\n- 상태: 완료\n\n## 완료 조건\n- [ ] 환불 기한은 7일이다\n";
    let open = "# 003 환불 기한 7일 안내 만들기\n\n- 상태: 대기\n\n## 완료 조건\n- [x] 환불 기한은 7일이다\n- [ ] 환불 기한은 7일이다\n\n## 기록\n- 환불 기한은 7일이다\n";
    let x = repo(&[
        ("company/tried.md", "- 환불 기한: 7일\n"),
        (
            "company/decisions/0001-refund.md",
            "- 환불 기한은 7일이다\n",
        ),
        ("company/session/claude.md", "- 환불 기한은 7일이다\n"),
        ("board/cards/002-a.md", card),
        ("board/cards/003-b.md", open),
    ]);
    let v = found(
        &x,
        &change(RULE, "환불 기한은 7일이다", "환불 기한은 14일이다"),
    );
    assert!(v.iter().all(|x| x.0 == "board/cards/003-b.md"), "{v:?}");
    assert_eq!(v.len(), 2, "열린 카드의 제목과 체크 안 한 조건: {v:?}");
}

#[test]
fn two_services_with_their_own_values() {
    let x = repo(&[
        (RULE, "- 환불 기한은 30일이다\n"),
        ("services/블록 밀기/done.md", "- 환불 기한은 30일이다\n"),
        ("services/가게 장부/done.md", "- 환불 기한은 45일이다\n"),
    ]);
    let v = found(
        &x,
        &change(RULE, "환불 기한은 30일이다", "환불 기한은 14일이다"),
    );
    assert_eq!(
        v.iter().find(|x| x.0.contains("블록")).unwrap().2,
        Kind::Certain
    );
    let own = v.iter().find(|x| x.0.contains("장부")).unwrap();
    assert_eq!((own.2, &own.3), (Kind::Apart, &None), "{v:?}");
    let v = found(
        &x,
        &change(
            "services/블록 밀기/done.md",
            "환불 기한은 30일이다",
            "환불 기한은 14일이다",
        ),
    );
    assert_eq!(v.len(), 1, "{v:?}");
    assert_eq!(
        (v[0].0.as_str(), v[0].2, &v[0].3),
        (RULE, Kind::Upper, &None)
    );
}

#[test]
fn a_customer_exception_is_not_overwritten() {
    let x = repo(&[
        (
            "company/facts.md",
            "- 하자보수 기간: 1년\n- 가나포장 하자보수: 2년 (이번 한 번만)\n",
        ),
        (
            "services/블록 밀기/done.md",
            "- 다라식품은 예외로 하자보수 기간 1년에 반년을 더한다\n",
        ),
    ]);
    let v = found(
        &x,
        &change(
            "company/facts.md",
            "하자보수 기간: 1년",
            "하자보수 기간: 6개월",
        ),
    );
    assert!(v.iter().all(|x| x.2 == Kind::Apart), "{v:?}");
    assert_eq!(v.len(), 2, "{v:?}");
}

#[test]
fn a_lower_change_never_rewrites_the_level_above() {
    let x = repo(&[
        (RULE, "- 검토는 2일 안에 끝낸다\n"),
        ("roles/reviewer/role.md", "- 검토는 2일 안에 끝낸다\n"),
    ]);
    let v = found(
        &x,
        &change(
            "roles/reviewer/role.md",
            "검토는 2일 안에 끝낸다",
            "검토는 3일 안에 끝낸다",
        ),
    );
    assert_eq!(v.len(), 1);
    assert_eq!((v[0].2, &v[0].3), (Kind::Upper, &None));
}

#[test]
fn a_word_value_in_the_notebook() {
    let x = repo(&[
        (
            "company/people.md",
            "| 사람 | 일 |\n|---|---|\n| 홍길동 | 개발팀장 |\n",
        ),
        (
            "roles/developer/role.md",
            "- 새 라이브러리는 개발팀장 홍길동에게 먼저 묻는다\n- 홍길동 생일은 챙긴다\n",
        ),
    ]);
    let v = found(
        &x,
        &change("company/facts.md", "개발팀장: 홍길동", "개발팀장: 성춘향"),
    );
    assert_eq!(
        one(&v, "라이브러리").unwrap().3.as_deref(),
        Some("- 새 라이브러리는 개발팀장 성춘향에게 먼저 묻는다")
    );
    assert_eq!(
        one(&v, "| 홍길동").unwrap().3.as_deref(),
        Some("| 성춘향 | 개발팀장 |")
    );
    assert!(
        one(&v, "생일").is_none_or(|x| x.2 != Kind::Certain),
        "{v:?}"
    );
}

#[test]
fn english() {
    let x = repo(&[(
        "services/shop/done.md",
        "- The refund window is 7 days\n- Shipping takes 7 days\n- The refund window is not 7 days for gift cards\n",
    )]);
    let v = found(
        &x,
        &change(
            RULE,
            "The refund window is 7 days",
            "The refund window is 14 days",
        ),
    );
    assert_eq!(
        v.iter().filter(|x| x.2 == Kind::Certain).count(),
        1,
        "{v:?}"
    );
    assert!(one(&v, "Shipping").is_none(), "{v:?}");
    assert_eq!(one(&v, "gift").unwrap().2, Kind::Read);
}

#[test]
fn history_is_marked_not_rewritten() {
    let past = past_changes(&format!(
        "{}{}\n",
        changes_head(Lang::Ko),
        change_line("2026-12-25", "마감일: 25일", "마감일: 20일", "홍길동")
    ));
    assert_eq!(
        mark(Lang::Ko, "마감일 25일로 계산하는 화면을 만들었다", &past).as_deref(),
        Some("[그 뒤 바뀜: 마감일 20일]")
    );
    assert_eq!(mark(Lang::Ko, "25일 입출고 내역을 고쳤다", &past), None);
    assert_eq!(mark(Lang::Ko, "마감일 20일로 바꿨다", &past), None);
}

#[test]
fn three_thousand_lines_are_fast() {
    let lines: String = (0..3000)
        .map(|i| {
            format!(
                "- 항목{i} 보관 기간은 {}일이다 그리고 담당{} 팀이 본다\n",
                i % 90,
                i % 40
            )
        })
        .collect();
    let files = [(RULE.to_string(), lines)];
    let start = std::time::Instant::now();
    let x = Index::new(&files);
    let built = start.elapsed();
    let start = std::time::Instant::now();
    let n = find(
        &x,
        &change(RULE, "환불 기한은 7일이다", "환불 기한은 14일이다"),
    )
    .len();
    assert_eq!(x.entries.len(), 3000);
    eprintln!("3000줄: 색인 {built:?}, 찾기 {:?}, {n}곳", start.elapsed());
    assert!(start.elapsed().as_secs() < 2 && built.as_secs() < 5);
    let start = std::time::Instant::now();
    for i in 0..200 {
        let line = format!("항목{i} 보관 기간은 {}일이다", i % 90);
        find(&x, &change(RULE, &line, &line));
    }
    eprintln!("3000줄에서 200번: {:?}", start.elapsed());
}

#[test]
#[ignore]
fn eval() {
    fn walk(root: &std::path::Path, d: &std::path::Path, out: &mut Vec<(String, String)>) {
        for f in std::fs::read_dir(d).unwrap().flatten() {
            let p = f.path();
            if p.is_dir() {
                walk(root, &p, out);
            } else if let Ok(t) = std::fs::read_to_string(&p) {
                out.push((
                    p.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                    t,
                ));
            }
        }
    }
    let cases = std::fs::read_to_string(std::env::var("DENDRA_LINKS_EVAL").unwrap()).unwrap();
    for c in cases.lines().filter(|l| !l.is_empty()) {
        let f: Vec<&str> = c.split('\t').collect();
        let root = std::path::PathBuf::from(f[0]);
        let mut files = Vec::new();
        walk(&root, &root, &mut files);
        let x = Index::new(&files);
        println!("== {} ({}줄) {} -> {}", f[0], x.entries.len(), f[2], f[3]);
        for h in find(&x, &change(f[1], f[2], f[3])) {
            let e = &x.entries[h.at];
            println!(
                "  {:?} {}:{} {} => {:?}",
                h.kind,
                e.path,
                e.line + 1,
                e.text(),
                h.new_raw
            );
        }
    }
}

#[test]
fn past_lines_and_card_titles_are_never_certain() {
    for line in [
        "- 환불 기한이 7일이었던 때의 반응을 살펴봤다",
        "- 환불 기한 7일로 안내를 보냈음",
    ] {
        assert!(super::past(line), "{line}");
    }
    for line in [
        "- 환불 기한은 7일이다",
        "- 환불 기한 7일이 남아 있다고 알린다",
    ] {
        assert!(!super::past(line), "{line}");
    }
}

#[test]
fn the_same_amount_in_another_form_is_the_same() {
    let v = |s: &str| values(s).into_iter().next().unwrap();
    let base = v("950만 원");
    for s in ["9,500,000원", "9500000", "950만원", "9.5M KRW", "₩9.5M"] {
        assert!(base.same(&v(s)), "{s} {:?}", values(s));
    }
    assert!(v("1.5억").same(&v("150,000,000원")));
    assert!(v("1억 5천만 원").same(&v("150,000,000원")));
    assert!(v("$9.5k").same(&v("$9,500")));
    for (a, b) in [("30%", "0.3"), ("1500원", "1500"), ("$10000", "10000원")] {
        assert!(!v(a).same(&v(b)), "{a} {b}");
    }
    assert_eq!(v("12 M/M").number, "12");
    assert_eq!(v("5만 명").number, "50000");
    let x = repo(&[(RULE, "- 개발 단가는 9,500,000원이다\n")]);
    let hits = found(
        &x,
        &change(RULE, "개발 단가는 950만 원", "개발 단가는 1000만 원"),
    );
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].2, Kind::Read);
}

#[test]
fn a_person_in_a_table_row_is_found_by_the_old_name() {
    let x = repo(&[
        (
            "company/people.md",
            "| 이름 | 담당 |\n|---|---|\n| 홍길동 | 개발팀장. 블록 밀기에 새 도구를 승인한다 |\n| 성춘향 | 개발자 |\n",
        ),
        ("services/블록 밀기/done.md", "- 도구는 적게 쓴다\n"),
    ]);
    let hits = found(
        &x,
        &change("company/facts.md", "개발팀장: 홍길동", "개발팀장: 이몽룡"),
    );
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!(hits[0].1.starts_with("| 홍길동"));
    assert_eq!(hits[0].2, Kind::Read);
}

#[test]
fn a_weekday_in_a_rule_is_offered_to_read() {
    let x = repo(&[(
        "company/style/README.md",
        "- 주간 점검 회의 준비는 월요일 전에 끝낸다\n- 월요일에는 쉰다\n",
    )]);
    let hits = found(
        &x,
        &change(
            RULE,
            "주간 점검 회의는 월요일에 한다",
            "주간 점검 회의는 화요일에 한다",
        ),
    );
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!(hits[0].1.contains("준비"));
}

#[test]
fn closed_cards_and_talks_are_not_connected() {
    let card = |state: &str, cond: &str, node: &str| {
        format!(
            "# 001 환불 기한 7일\n\n- 상태: {state} (설명)\n- 노드: {node}\n\n## 완료 조건\n- [ ] {cond}\n"
        )
    };
    let lines = |t: &str| entries("board/cards/001-a.md", t).len();
    for s in ["완료", "취소", "종료", "done", "canceled", "ended"] {
        assert_eq!(lines(&card(s, "환불 기한 7일 안내", "<>")), 0, "{s}");
    }
    assert_eq!(lines(&card("대기", "<확인할 문장>", "3@ab")), 0);
    assert!(lines(&card("대기", "<확인할 문장>", "<>")) > 0);
    assert!(lines(&card("대기", "환불 기한 7일 안내", "3@ab")) > 0);
    assert!(lines(&card("진행", "<확인할 문장>", "3@ab")) > 0);
    assert!(card_closed(&card("취소", "x", "<>")));
    assert!(!card_closed(&card("대기", "x", "<>")));
}

#[test]
fn dropped_conditions_are_named_and_easy_to_keep() {
    let old = "950만 원 (2026년 12월부터, 이미 나간 견적은 900만 원 그대로)";
    let (words, kept) = dropped(
        old,
        "1000만원 (이미 나간 견적은 그대로)",
        "",
        std::iter::empty(),
    )
    .unwrap();
    assert_eq!(
        words,
        ["2026년 12월부터", "이미 나간 견적은 900만 원 그대로"]
    );
    assert_eq!(
        kept.unwrap(),
        "1000만원 (2026년 12월부터, 이미 나간 견적은 900만 원 그대로)"
    );
    assert!(
        dropped(
            old,
            "1000만원 (이미 나간 견적은 그대로)",
            "2026년 12월 조건과 900만 원은 빼 줘",
            std::iter::empty()
        )
        .is_none()
    );
    assert!(dropped("7일", "14일", "", std::iter::empty()).is_none());
    assert!(dropped("홍길동", "이몽룡", "", ["홍길동"].into_iter()).is_none());
    let (words, _) = dropped("7일, 가나포장은 예외", "14일", "", ["가나포장"].into_iter()).unwrap();
    assert_eq!(words, ["가나포장은 예외"]);
}

#[test]
fn 초안의_표에_남은_옛_값을_올린다() {
    let old = "레벨은 다섯 판마다 쉬는 판 하나를 넣고, 한 판은 90초 안에 끝나게 만든다(한 수에 6초쯤으로 계산)";
    let new = old.replace("90초", "75초");
    let x = repo(&[
        (RULE, &format!("- {old}\n")),
        (
            "drafts/다음게임.md",
            "- 한 판은 90초 안에 끝나게 만든다. 한 수 6초로 잡는다.\n\n| v3 | 이 초안 | 까닭 |\n|---|---|---|\n| 100레벨 18수 | 최대 15수 | 한 판 90초 기준 |\n",
        ),
    ]);
    let v = found(&x, &change(RULE, old, &new));
    let row = one(&v, "100레벨").expect("표 줄");
    assert_eq!((row.2, &row.3), (Kind::Read, &None), "{v:?}");

    let old = "첫 투자는 한 곳에 2억~7억 원을 넣어 지분 8~12%를 보며, 후속까지 합쳐 한 곳에 10억 원까지 넣는다";
    let new = old.replace("7억", "5억");
    let x = repo(&[
        (RULE, &format!("- {old}\n")),
        (
            "drafts/미팅질문.md",
            "| 항목 | 계산 | 결과 |\n|---|---|---|\n| 우리 조건 | 8% = 6.24억, 7억 = 9.0% | 넣어야 함 |\n| 남은 현금 | 7억 | 8개월 |\n",
        ),
    ]);
    let v = found(&x, &change(RULE, old, &new));
    assert_eq!(one(&v, "우리 조건").expect("표 줄").2, Kind::Read, "{v:?}");
    assert!(one(&v, "남은 현금").is_none(), "{v:?}");
}

#[test]
fn 이미_새_값인_초안은_올리지_않는다() {
    let x = repo(&[
        (RULE, "- 하자보수는 2년이 기본이다\n"),
        (
            "drafts/답장.md",
            "하자보수 기간을 다시 안내드립니다. 표준 하자보수 기간은 1년입니다. 앞서 2년 무상으로 안내드린 것은 확정이 아닙니다.\n",
        ),
    ]);
    let v = found(
        &x,
        &change(
            RULE,
            "하자보수는 2년이 기본이다",
            "하자보수는 1년이 기본이다",
        ),
    );
    assert!(v.iter().all(|h| h.0 != "drafts/답장.md"), "{v:?}");
}

#[test]
fn 색과_카드_번호의_숫자는_값이_아니다() {
    let nums = |s: &str| values(s).into_iter().map(|v| v.number).collect::<Vec<_>>();
    assert!(nums("벽 #6f6253, 먼지 #8a7a63/#fff, 카드 #054").is_empty());
    assert_eq!(
        nums("모서리 18%, 버튼 #1 12px, 색 #d99a1e 뒤 20일"),
        ["18", "1", "12", "20"]
    );
    let x = repo(&[(
        "company/facts.md",
        "- 퍼즐 D1 목표: 38%\n- 퍼즐 D7 목표: 16%\n",
    )]);
    let v = found(
        &x,
        &change(
            "services/퍼즐/done.md",
            "퍼즐 색: 배경 #f6f1e7, 글자 #3b342a, 벽 #6f6253, 주 버튼 #a9522a, 별 #d99a1e",
            "퍼즐 색: 새 시안의 색을 따른다",
        ),
    );
    assert!(v.is_empty(), "{v:?}");
}

#[test]
fn 한쪽만_고친_줄과_앞으로_바뀔_값을_가린다() {
    let left = |old: &str, new: &str, was: &str, now: &str| {
        let c = Change {
            path: "company/facts.md".into(),
            old: old.into(),
            new: new.into(),
        };
        left_behind(&c, was, now, "2026-12-27")
    };
    let count = |now| {
        left(
            "검색 개수: 20개",
            "검색 개수: 50개",
            "20개씩 보이고 20개가 안 되면",
            now,
        )
    };
    assert!(count("50개씩 보이고 20개가 안 되면"));
    assert!(!count("50개씩 보이고 50개가 안 되면"));
    assert!(!left(
        "개수: 20개",
        "개수: 50개",
        "20개씩 본다",
        "20개씩 볼까"
    ));
    let word = |new, now| {
        left(
            "교육 주: 첫째 주",
            new,
            "첫째 주에 열고 첫째 주에 닫는다",
            now,
        )
    };
    assert!(word("교육 주: 둘째 주", "둘째 주에 열고 첫째 주에 닫는다"));
    assert!(!word("교육 주: 둘째 주", "둘째 주에 열고 둘째 주에 닫는다"));
    assert!(!left(
        "확인: 전화",
        "확인: 전화나 문자",
        "전화로 하고 전화를 못 받으면",
        "전화나 문자로 하고 전화를 못 받으면"
    ));
    assert!(left(
        "바탕색: #c96b3c",
        "바탕색: #1a2b3c",
        "#c96b3c을 쓰고 #C96B3C보다 밝게",
        "#1a2b3c을 쓰고 #C96B3C보다 밝게"
    ));

    let open = |start: &str, now: &str| {
        left(
            "여는 때: 오전 10시",
            &format!("여는 때: {start}부터 오전 11시"),
            "오전 10시에 열고 오전 10시 전에는 받지 않는다",
            now,
        )
    };
    let one = |start: &str| {
        open(
            start,
            &format!("오전 10시에 열고({start}부터 오전 11시) 오전 10시 전에는 받지 않는다"),
        )
    };
    for start in ["다음 달", "3월", "2027년 2월", "2027년", "2026년 12월 30일"] {
        assert!(!one(start), "{start}");
    }
    for start in [
        "지난 11월",
        "11월",
        "12월",
        "2026년 11월",
        "2026년 12월",
        "2026년 12월 1일",
        "개편",
    ] {
        assert!(one(start), "{start}");
    }
    assert!(open(
        "3월",
        "오전 10시에 열고(3월부터 오전 11시) 오전 11시 전에는 받지 않는다"
    ));
    assert!(open("3월", "오전 11시에 열고 오전 10시 전에는 받지 않는다"));
    assert!(open(
        "3월",
        "오전 10시에 열고(3월부터 바뀜) 오전 10시 전에는 받지 않는다"
    ));
    let gift = |now| {
        left(
            "선물: 스티커",
            "선물: 3월부터 머그컵",
            "스티커를 주고 스티커가 없으면 묻는다",
            now,
        )
    };
    assert!(!gift(
        "스티커(3월부터 머그컵)를 주고 스티커(3월부터 머그컵)가 없으면 묻는다"
    ));
    assert!(gift("머그컵을 주고 스티커가 없으면 묻는다"));
    assert!(!left(
        "Fee: $30",
        "Fee: $40 from March",
        "The fee is $30 and never above $30",
        "The fee is $30 ($40 from March) and never above $30"
    ));
}

#[test]
fn only_values_that_are_old_now_are_looked_for() {
    let past = past_changes(
        "# 바뀐 기록\n\n\
         - 2026-12-25 | 최대 고객 비중이 30%를 넘으면 조건 → 최대 고객 비중이 25%를 넘으면 조건 | 가\n\
         - 2026-12-25 | 한 곳에 10억 원까지 → 한 곳에 12억 원까지 | 가\n\
         - 2026-12-25 | 첫 2억~7억, 모두 10억 원까지 → 첫 2억~5억, 모두 10억 원까지 | 가\n\
         - 2026-12-25 | 첫 2억~5억, 모두 10억 원까지 → 첫 2억~5억, 모두 12억 원까지 | 가\n\
         - 2026-12-26 | 가격: 3900원 → 가격: 4100원 | 가\n\
         - 2026-12-26 | 목표: 38% → 목표: 38% (2월부터 40%) | 가\n\
         - 2026-12-27 | 최대 고객 비중이 25%를 넘으면 조건 → 최대 고객 비중이 30%를 넘으면 조건 | 가\n\
         - 2026-12-27 | 가격: 4100원 → 가격: 4400원 | 가\n",
    );
    let got: Vec<(String, String)> = still_old(&past)
        .into_iter()
        .map(|c| (c.old, c.new))
        .collect();
    let want = [
        ("한 곳에 10억 원까지", "한 곳에 12억 원까지"),
        (
            "첫 2억~7억, 모두 10억 원까지",
            "첫 2억~5억, 모두 12억 원까지",
        ),
        ("가격: 3900원", "가격: 4400원"),
        (
            "최대 고객 비중이 25%를 넘으면 조건",
            "최대 고객 비중이 30%를 넘으면 조건",
        ),
        ("가격: 4100원", "가격: 4400원"),
    ];
    assert_eq!(got, want.map(|(a, b)| (a.to_string(), b.to_string())));
}

#[test]
fn papers_of_a_past_month_are_records() {
    for (f, past) in [
        ("점검_2026-11.md", true),
        ("docs/2025-12-31 회의.md", true),
        ("CHANGELOG.md", true),
        ("한장_2026-12말.md", false),
        ("drafts/안건-2027-01-05.md", false),
        ("심의메모.md", false),
        ("전화 010-1234-56.md", false),
    ] {
        assert_eq!(past_paper(f, "2026-12-27"), past, "{f}");
    }
}

#[test]
fn 말로_쓴_기한과_수를_값으로_읽는다() {
    let got = |s: &str| -> Vec<String> {
        values(s)
            .into_iter()
            .map(|v| format!("{}{}", v.number, v.unit))
            .collect()
    };
    for (s, want) in [
        ("답글은 하루 안에 나오고", "1일"),
        ("답은 이틀이면 된다", "2일"),
        ("첫 미팅 뒤 일주일 안에 답한다", "7일"),
        ("유효기간은 보름", "15일"),
        ("한 달 뒤, 두달 뒤", "1개월 2개월"),
        ("반년 동안 석 달치", "6개월 3개월"),
        ("광고는 하루 다섯 번까지", "5번"),
        ("광고는 하루 5번까지", "5번"),
        ("이틀에 한 번 본다", ""),
        ("세 명이 두 시간씩", "3명 2시간"),
        ("within two weeks, five days left", "2주 5일"),
        ("2 weeks", "2주"),
    ] {
        assert_eq!(got(s).join(" "), want, "{s}");
    }
    for s in [
        "타이틀 화면",
        "보름달",
        "세 개발자",
        "두 달러",
        "두 번째 판",
        "하루 정리",
        "하루 평균 매출",
        "하루하루",
        "한 번 더 본다",
        "한 곳에 몰린 매출",
        "무한 달리기",
        "tone days",
        "네, 번호를 드릴게요",
    ] {
        assert_eq!(got(s), Vec::<String>::new(), "{s}");
    }
}

#[test]
fn 말로_쓴_옛_기한이_남은_줄을_찾고_저절로_바꾸지는_않는다() {
    let role = "- 좋은 결과: 짧은 해요체이며, 별 하나 리뷰 답글은 하루 안에 나오고 원인을 모르면 확인 중이라고 쓴다.";
    let x = Index::new(&[(
        "roles/마케팅/role.md".to_string(),
        format!("# 마케팅\n\n- 담당: 스토어 리뷰 답글, 업데이트 노트\n{role}\n"),
    )]);
    let c = Change {
        path: "company/rules/work.md".into(),
        old: "스토어 별 하나 리뷰에는 하루 안에 답글을 단다. 원인을 아직 모르면 확인 중이라고 먼저 답한다.".into(),
        new: "스토어 별 하나 리뷰에는 12시간 안에 답글을 단다. 원인을 아직 모르면 확인 중이라고 먼저 답한다.".into(),
    };
    let hits = find(&x, &c);
    let first = &hits[0];
    assert_eq!(x.entries[first.at].raw, role);
    assert!(first.has_old && first.kind == Kind::Read && first.new_raw.is_none());

    let x = Index::new(&[(
        "company/rules/care.md".to_string(),
        "# 응대\n\n- 환불 기한은 일주일이다\n- 보상 광고는 하루 다섯 번까지다\n".to_string(),
    )]);
    for (old, new, line) in [
        (
            "환불 기한은 7일이다",
            "환불 기한은 14일이다",
            "- 환불 기한은 일주일이다",
        ),
        (
            "보상 광고는 하루 5번까지다",
            "보상 광고는 하루 3번까지다",
            "- 보상 광고는 하루 다섯 번까지다",
        ),
    ] {
        let c = Change {
            path: "company/rules/work.md".into(),
            old: old.into(),
            new: new.into(),
        };
        let hits = find(&x, &c);
        assert_eq!(hits.len(), 1, "{old}");
        assert_eq!(x.entries[hits[0].at].raw, line);
        assert!(hits[0].has_old && hits[0].new_raw.is_none(), "{old}");
    }
}
