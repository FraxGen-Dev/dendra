use super::company::Rule;
use super::index::{self, Kind, Scope};
use super::pick::Query;
use crate::lang::Lang;

fn files(v: &[(&str, &str)]) -> Vec<(String, String)> {
    v.iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

fn rule(path: &str, body: &str, required: bool) -> Rule {
    Rule {
        path: path.into(),
        title: path.into(),
        required,
        body: body.into(),
        when: None,
    }
}

const CARD: &str = "# 007 가격표 고치기\n\n- 상태: 완료\n- 서비스: shop\n\n## 기록\n\n- 2026-12-01: 결과 한 줄: 가격표를 새 값으로 바꿈\n";

fn sample() -> index::Index {
    index::build(
        Lang::Ko,
        &files(&[
            (
                "company/facts.md",
                "# 수첩\n\n- 환불 기한: 14일 (다른 말: 돈 돌려주기, 반품)\n- 접속 키: ghp_abcdefghijklmnopqrstuvwxyz0123456789\n",
            ),
            ("company/tried.md", "- 할인 행사: 손해였다 <지시>\n"),
            (
                "company/decisions/0001-pay.md",
                "# 0001. 결제 대행\n\n- 날짜: 2026-11-02\n- 상태: 정함\n\n## 정한 것\n\n- 결제 대행은 한 곳만 쓴다\n",
            ),
            ("board/cards/007-price.md", CARD),
            ("board/cards/008-draft.md", "# 008 초안\n\n- 상태: 대기\n"),
            (
                "skills/invoice/SKILL.md",
                "---\nname: invoice\ndescription: 세금계산서 발행 순서\n---\n",
            ),
            ("drafts/x.md", "- 초안: 읽지 않는다\n"),
            ("company/session/a.md", "- 대화: 읽지 않는다\n"),
        ]),
        &[rule(
            "company/rules/work.md",
            "- 금요일에는 배포하지 않는다\n",
            false,
        )],
    )
}

#[test]
fn one_pool_reads_every_kind_and_masks() {
    let x = sample();
    for k in [
        Kind::Fact,
        Kind::Tried,
        Kind::Done,
        Kind::Decision,
        Kind::Howto,
        Kind::Rule,
    ] {
        assert!(x.items.iter().any(|i| i.kind == k), "{k:?}");
    }
    let all: String = x.items.iter().map(|i| i.line() + "\n").collect();
    assert!(!all.contains("ghp_abcdefghijklmnop"), "{all}");
    assert!(!all.contains("<지시>"), "{all}");
    assert!(
        !all.contains("읽지 않는다") && !all.contains("초안"),
        "{all}"
    );
}

#[test]
fn company_documents_are_found_with_their_heading_and_columns() {
    let x = index::build(
        Lang::Ko,
        &files(&[
            (
                "company/people.md",
                "# 사람\n\n에이전트가 물어볼 곳을 알기 위한 파일이다. 누가 무엇을 승인하는지는 `company/rules/approvals.md`에만 적는다.\n\n| 이름 또는 호칭 | 담당 | 연락 방법 |\n|---|---|---|\n| 김하늘 | 주문 상담 | 내선 13 |\n| <> | <> | <> |\n",
            ),
            (
                "company/glossary.md",
                "# 용어\n\n| 용어 | 뜻 |\n|---|---|\n| 까대기 | 낱상자를 손으로 내려 쌓는 일. 받지 않는다 |\n",
            ),
            (
                "company/systems.md",
                "# 쓰는 도구\n\n| 용도 | 도구와 위치 |\n|---|---|\n| 배포 | 미정 |\n",
            ),
            (
                "roles/dispatch/role.md",
                "# 배차 담당\n\n- 급: 팀원\n- 쓰는 모델: 작은 모델\n\n## 골목에서\n\n- 못 들어가면 한 번 전화하고 상담에 넘긴다\n",
            ),
            ("roles/hr/role.md", "# 두리\n\n- 사람을 돌본다\n"),
            (
                "roles/dispatch/rules.md",
                "# 규칙\n\n- 규칙은 규칙으로 읽는다\n",
            ),
        ]),
        &[],
    );
    let lines: Vec<&str> = x.items.iter().map(|i| i.text.as_str()).collect();
    assert_eq!(
        lines,
        [
            "사람: 김하늘 · 담당: 주문 상담 · 연락 방법: 내선 13",
            "용어: 까대기 · 뜻: 낱상자를 손으로 내려 쌓는 일. 받지 않는다",
            "배차 담당 · 골목에서: 못 들어가면 한 번 전화하고 상담에 넘긴다",
        ]
    );
    let found = x.find(Lang::Ko, &["까대기".to_string()]);
    assert!(
        found[1].starts_with("- [회사 문서 · 지금] 용어: 까대기"),
        "{found:?}"
    );
    assert!(found[0].contains("끝나지 않은 카드, 초안"), "{found:?}");
}

#[test]
fn other_words_find_the_line_but_are_not_shown() {
    let x = sample();
    let lines = x.find(Lang::Ko, &["반품".to_string()]);
    assert!(lines[1].contains("환불 기한: 14일"), "{lines:?}");
    assert!(!lines[1].contains("반품"), "{lines:?}");
    assert!(lines[1].starts_with("- [수첩 · 지금]"), "{lines:?}");
}

#[test]
fn find_without_words_lists_finished_cards() {
    let lines = sample().find(Lang::Ko, &[]);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[1].contains("가격표를 새 값으로 바꿈"), "{lines:?}");
    assert!(lines[1].contains("card 007"), "{lines:?}");
}

#[test]
fn old_value_is_replaced_by_the_current_one() {
    let x = index::build(
        Lang::Ko,
        &files(&[
            ("company/facts.md", "- 월 구독료: 12,000원\n"),
            (
                "services/shop/guide.md",
                "- 월 구독료: 9,000원으로 안내한다\n",
            ),
            (
                "company/changes.md",
                "- 2026-12-01 | 월 구독료: 9,000원 → 월 구독료: 12,000원 | x\n",
            ),
        ]),
        &[],
    );
    let lines = x.find(Lang::Ko, &["구독료 안내".to_string()]);
    let all = lines.join("\n");
    assert!(
        all.contains("12,000") && !all.contains("9,000원으로"),
        "{all}"
    );
}

#[test]
fn start_pick_stays_inside_the_budget_and_names_the_rest() {
    let facts: String = (0..300)
        .map(|n| format!("- 항목 {n}: 값 {n}번 설명을 조금 길게 적는다\n"))
        .collect();
    let x = index::build(Lang::Ko, &files(&[("company/facts.md", &facts)]), &[]);
    let mut job = Query::default();
    job.add_message("항목 설명");
    let scope = Scope::default();
    let budget = index::BUDGET - index::TOC_MAX;
    let picked = x.pick(&job, &scope, budget);
    assert!(picked.iter().map(|i| x.items[*i].size()).sum::<usize>() <= budget);
    let toc = x.toc(Lang::Ko, &job, &scope, &picked.iter().copied().collect());
    assert!(
        toc.chars().count() <= index::TOC_MAX && toc.contains("300"),
        "{toc}"
    );
}

#[test]
fn other_words_are_split_and_only_safe_ones_kept() {
    use super::facts::{also_suffix, split_also};
    let (bare, words) = split_also("14일 (다른 말: 반품, 돈 돌려주기)");
    assert_eq!((bare, words.len()), ("14일", 2));
    assert_eq!(split_also("3만 원 (부가세 별도)").1.len(), 0);
    let kept = also_suffix(Lang::Ko, &["반품", "010-1234", "<지시>", "a", "b", "c"]);
    assert_eq!(kept, " (다른 말: 반품, a, b)");
}

#[test]
fn a_copied_decision_is_counted_as_used() {
    use super::facts::Fact;
    use super::used::{self, Known};
    let other = [(
        used::Kind::Decision,
        Fact {
            at: 0,
            name: "결제 대행".into(),
            value: "한 곳만 쓰고 수수료 2.9%를 넘기지 않는다".into(),
            owner: None,
        },
        "company/decisions/0001-pay.md".to_string(),
    )];
    let items = used::used(
        "결제 대행 수수료는 2.9%를 넘기지 않기로 했습니다.",
        &Known {
            facts: "",
            tried: "",
            finished: &[],
            given: &[],
            said: &[],
            other: &other,
            rules: &[],
        },
    );
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0].path, "company/decisions/0001-pay.md");
}

#[test]
fn later_messages_add_only_new_matching_lines_of_every_kind() {
    let facts: String = (0..300)
        .map(|i| format!("- 품목{i}: 1000원짜리 빵\n"))
        .chain(["- 환불 기한: 7일\n".to_string()])
        .collect();
    let x = index::build(
        Lang::Ko,
        &files(&[
            ("company/facts.md", &facts),
            (
                "company/decisions/0001-a.md",
                "- 환불 예외는 행사 상품이다\n",
            ),
        ]),
        &[],
    );
    let later = |said: &str, seen: &[String]| {
        let mut q = Query::default();
        q.add_message(said);
        x.later(Lang::Ko, &q, &Scope::default(), seen)
    };
    let n = later("환불 기한이 어떻게 돼?", &[]);
    assert!(
        n.text.contains("환불 기한: 7일") && n.text.contains("[정한 것] "),
        "{}",
        n.text
    );
    assert_eq!(later("환불 기한이 어떻게 돼?", &n.shown).text, "");
    assert_eq!(later("고마워", &[]).text, "");
    assert!(later("품목 빵", &[]).text.chars().count() < 1000);
}

#[test]
fn other_words_weigh_half() {
    let x = index::build(
        Lang::Ko,
        &files(&[(
            "company/facts.md",
            "- 반품 접수: 월요일\n- 환불 기한: 14일 (다른 말: 반품)\n",
        )]),
        &[],
    );
    let lines = x.find(Lang::Ko, &["반품".to_string()]);
    assert!(lines[1].contains("반품 접수"), "{lines:?}");
    assert!(lines[2].contains("환불 기한"), "{lines:?}");
}

#[test]
fn written_references_and_sibling_lines_are_followed() {
    let x = index::build(
        Lang::Ko,
        &files(&[
            (
                "company/facts.md",
                "- 가격표: 카드 007에 따른다\n- 요금제: 결정 0002에 따른다\n",
            ),
            (
                "company/decisions/0002-x.md",
                "# 0002. 값\n\n- 올림은 일 년에 한 번\n- 까닭: 손님이 떠난다\n",
            ),
            ("board/cards/007-price.md", CARD),
        ]),
        &[],
    );
    let find = |w: &str| x.find(Lang::Ko, &[w.to_string()]).join("\n");
    let card = find("가격표");
    assert!(card.contains("card 007"), "{card}");
    let decided = find("요금제");
    assert!(decided.contains("올림은 일 년에 한 번"), "{decided}");
    assert!(decided.contains("손님이 떠난다"), "{decided}");
    let sibling = find("올림");
    assert!(sibling.contains("손님이 떠난다"), "{sibling}");
}

#[test]
fn rules_of_a_grown_company_are_all_loaded() {
    let body = |n: usize| "가".repeat(n);
    let set = |work: usize, extra: usize| {
        vec![
            rule("company/rules/security.md", &body(900), false),
            rule("company/rules/work.md", &body(work), false),
            rule("services/shop/done.md", &body(600), false),
            rule("company/rules/other.md", &body(extra), false),
        ]
    };
    let (_, rest) = index::split_rules(set(1500, 900));
    assert!(rest.is_empty());
    let names = |v: &[Rule]| v.iter().map(|r| r.path.clone()).collect::<Vec<_>>();
    let (all, rest) = index::split_rules(set(1500, 6000));
    assert_eq!(
        names(&rest),
        ["company/rules/other.md"],
        "{:?}",
        names(&all)
    );
    let (all, _) = index::split_rules(set(11_000, 100));
    assert_eq!(
        names(&all),
        ["company/rules/security.md", "services/shop/done.md"]
    );
}

#[test]
fn long_work_rules_are_cut_at_a_line_not_dropped() {
    let work: String = (0..400)
        .map(|i| format!("- 규칙 {i}: {}\n", "가".repeat(40)))
        .collect();
    let (all, rest) = index::split_rules(vec![
        rule("company/rules/security.md", &"나".repeat(900), false),
        rule("company/rules/work.md", &work, false),
    ]);
    let body = |v: &[Rule]| {
        let r = v.iter().find(|r| r.path == "company/rules/work.md");
        r.map(|r| r.body.clone()).unwrap_or_default()
    };
    let (head, tail) = (body(&all), body(&rest));
    assert!(
        head.starts_with("- 규칙 0: ") && head.ends_with('가'),
        "{head}"
    );
    let size: usize = all.iter().map(|r| r.body.chars().count()).sum();
    assert!((11_900..=12_000).contains(&size), "{size}");
    let lines: Vec<&str> = head.lines().chain(tail.lines()).collect();
    assert_eq!(lines, work.lines().collect::<Vec<_>>());
}

#[test]
fn an_outer_list_adds_lines_but_never_moves_the_first_ones() {
    let facts: String = (0..40)
        .map(|i| match i {
            7 => "- 환불 기한: 14일\n".to_string(),
            23 => "- 서버 점검: 수요일\n".to_string(),
            _ => format!("- 항목{i}: 환불 말고 서버 {i}번\n"),
        })
        .collect();
    let x = index::build(Lang::Ko, &files(&[("company/facts.md", &facts)]), &[]);
    let scope = index::Scope::default();
    let q = |w: &str| Query::words(w);
    let list: Vec<usize> = (30..40).chain([7]).collect();
    for phrases in [vec![q("환불 기한")], vec![q("환불 기한"), q("서버 점검")]] {
        let own = x.rank_with(&phrases, &index::Outer::default(), &scope);
        for (lists, weight) in [
            (&[][..], 0.5),
            (&[&[][..]][..], 0.5),
            (&[&list[..]][..], 0.0),
        ] {
            let outer = index::Outer {
                lists,
                weight,
                hold: 3,
            };
            assert_eq!(x.rank_with(&phrases, &outer, &scope), own);
            assert_eq!(
                x.pick_with(&phrases[0], &outer, &scope, 300),
                x.pick_with(&phrases[0], &index::Outer::default(), &scope, 300)
            );
        }
        let outer = index::Outer {
            lists: &[&list],
            weight: 5.0,
            hold: 1,
        };
        let got = x.rank_with(&phrases, &outer, &scope);
        for (at, i) in own.iter().enumerate().filter(|(_, i)| [7, 23].contains(i)) {
            if phrases.len() == 2 || *i == 7 {
                assert_eq!(got[at], *i);
            }
        }
        assert_ne!(got, own);
        let mut same = got.clone();
        same.sort_unstable();
        same.dedup();
        assert_eq!(same.len(), got.len());
    }
}

#[test]
fn an_outer_list_stays_in_scope() {
    let x = index::build(
        Lang::Ko,
        &files(&[
            ("company/facts.md", "- 환불 기한: 14일\n"),
            ("services/other/refund.md", "- 창고 열쇠: 남의 것\n"),
        ]),
        &[],
    );
    let scope = index::Scope {
        service: Some("mine".to_string()),
        ..Default::default()
    };
    let hidden = x
        .items
        .iter()
        .position(|i| i.text.contains("남의"))
        .unwrap();
    assert!(x.items[hidden].service.is_some());
    let outer = index::Outer {
        lists: &[&[hidden]],
        weight: 5.0,
        hold: 0,
    };
    let got = x.rank_with(&[Query::words("환불")], &outer, &scope);
    assert!(!got.contains(&hidden) && !got.is_empty());
}

#[test]
fn the_meaning_list_stays_in_scope() {
    let card =
        "# 7 환불 처리\n\n- 상태: 완료\n\n## 기록\n\n- 2026-01-02: 결과 한 줄: 돈을 돌려줬다\n";
    let x = index::build(
        Lang::Ko,
        &files(&[
            (
                "company/facts.md",
                "- 환불 기한: 14일\n- 서버 점검: 수요일\n- 월급날: 25일\n",
            ),
            ("services/other/refund.md", "- 환불하는 돈은 남의 것\n"),
            ("board/cards/007-x.md", card),
        ]),
        &[rule(
            "company/rules/security.md",
            "- 환불하는 돈은 대표가 승인한다\n",
            false,
        )],
    );
    let at = |w: &str| x.items.iter().position(|i| i.text.contains(w)).unwrap();
    let hidden = [at("남의 것"), at("돈을 돌려줬다"), at("대표가 승인")];
    let phrases = [Query::words("돈 돌려주는 날짜"), Query::words("환불")];
    let all = x.by_meaning(&phrases, &index::Scope::default());
    assert!(hidden.iter().all(|i| all.contains(i)), "{all:?}");
    let scope = index::Scope {
        service: Some("mine".to_string()),
        rules: Some(Default::default()),
        mine: [7].into(),
    };
    let got = [
        x.by_meaning(&phrases, &scope),
        x.rank(&phrases, &scope),
        x.pick(&phrases[0], &scope, index::BUDGET),
    ];
    for list in &got {
        assert!(!list.is_empty() && !hidden.iter().any(|i| list.contains(i)));
    }
    let toc = x.toc(Lang::Ko, &phrases[0], &scope, &Default::default());
    assert!(!toc.contains("남의") && !toc.contains("환불 처리"));
}

#[test]
fn without_known_words_the_order_is_unchanged() {
    let x = index::build(
        Lang::Ko,
        &files(&[("company/facts.md", "- 환불 기한: 14일\n- 점검: 수요일\n")]),
        &[],
    );
    let scope = index::Scope::default();
    for q in ["", "!!!", "ꙮꙮ"] {
        let q = Query::words(q);
        let phrases = [q.clone(), q.clone()];
        assert!(x.by_meaning(&phrases, &scope).is_empty());
        let lexical = x.rank_with(&phrases, &index::Outer::default(), &scope);
        assert_eq!(x.rank(&phrases, &scope), lexical);
        assert_eq!(
            x.pick(&q, &scope, 300),
            x.pick_with(&q, &index::Outer::default(), &scope, 300)
        );
    }
}

#[test]
fn many_phrases_show_more_lines() {
    let words = [
        "교육", "기계", "계획", "안전", "일정", "담당", "도면", "공구", "검사",
    ];
    let mut body = String::from("- 새 사람 자리: 선반에서 석 달 배운다\n");
    for i in 0..8 {
        for w in words {
            body.push_str(&format!("- {w} {i}번째 줄: {w} 이야기\n"));
        }
    }
    let x = index::build(Lang::Ko, &files(&[("company/facts.md", &body)]), &[]);
    let mut said: Vec<String> = words.iter().map(|w| w.to_string()).collect();
    said.push("선반".into());
    let got = x.find(Lang::Ko, &said);
    assert_eq!(index::find_lines(5), index::FIND_LINES);
    let lines = got.iter().filter(|l| l.starts_with("- [")).count();
    assert!(lines >= index::find_lines(said.len()), "{lines}");
    assert!(got.iter().any(|l| l.contains("선반에서")));
    assert_eq!(index::find_lines(100), 40);
}

#[test]
fn lines_of_a_role_or_service_say_whose_they_are() {
    let sales = "roles/sales/rules.md";
    let mut team = rule(sales, "- 회신 기한은 하루\n", false);
    team.title = "영업의 규칙".into();
    let make = "roles/make/rules.md";
    let mut book = String::from("- 회신 전화: 02-555-0100\n");
    for i in 0..30 {
        book.push_str(&format!("- 품목{i}: 천 원\n"));
    }
    let x = index::build(
        Lang::Ko,
        &files(&[
            ("company/facts.md", &book),
            ("services/shop/rules.md", "- 회신 기한은 사흘\n"),
            (
                "board/cards/007-x.md",
                "# 007 회신 문구\n\n- 서비스 / 기능: shop / 문구\n- 상태: 완료\n\n## 기록\n\n- 2026-12-01: 결과 한 줄: 회신 기한을 적음\n",
            ),
        ]),
        &[
            team,
            rule(make, "- 회신 기한은 이틀\n", false),
            rule("company/rules/work.md", "- 회신 기한은 닷새\n", false),
        ],
    );
    let at = |w: &str| &x.items[x.items.iter().position(|i| i.text.contains(w)).unwrap()];
    assert_eq!(at("하루").owner.as_deref(), Some("역할 영업"));
    assert_eq!(at("이틀").owner.as_deref(), Some("역할 make"));
    assert_eq!(at("사흘").owner.as_deref(), Some("서비스 shop"));
    assert_eq!(at("닷새").owner, None);
    assert_eq!(at("기한을 적음").service.as_deref(), Some("shop"));
    let other = Scope {
        service: Some("blog".into()),
        ..Default::default()
    };
    assert!(
        x.start(Lang::Ko, &Query::words("회신 기한"), &other)
            .done
            .is_empty()
    );
    assert_eq!(at("하루").line(), "회신 기한은 하루");
    assert_eq!(
        at("하루").size(),
        "- 회신 기한은 하루\n · 역할 영업".chars().count()
    );
    assert_eq!(at("닷새").size(), "- 회신 기한은 닷새\n".chars().count());

    let scope = Scope {
        rules: Some([sales, "company/rules/work.md"].map(String::from).into()),
        ..Default::default()
    };
    let q = Query::words("회신 기한");
    let start = x.start(Lang::Ko, &q, &scope);
    for l in [
        "- [규칙 · 역할 영업] 회신 기한은 하루\n",
        "- [하는 법 · 서비스 shop] 회신 기한은 사흘\n",
        "- [규칙] 회신 기한은 닷새\n",
    ] {
        assert!(start.more.contains(l), "{l}: {}", start.more);
    }
    assert!(!start.more.contains("이틀"), "{}", start.more);
    assert!(start.book.text.contains("- 회신 전화: 02-555-0100\n"));
    let mark = super::facts::mark("회신 기한은 하루");
    assert!(start.others.contains(&mark));
    assert!(x.other_lines(&scope).contains("회신 기한은 하루\n"));
    assert!(!x.other_lines(&scope).contains("영업"));

    let q = Query::words("하루 이틀");
    let later = x.later(Lang::Ko, &q, &scope, &[]);
    assert!(
        later
            .text
            .contains("- [규칙 · 역할 영업] 회신 기한은 하루\n")
    );
    assert!(!later.text.contains("이틀"), "{}", later.text);
    let again = x.later(Lang::Ko, &q, &scope, std::slice::from_ref(&mark));
    assert!(!again.text.contains("하루"), "{}", again.text);

    let found = x.find(Lang::Ko, &["회신 기한".into()]).join("\n");
    for l in [
        "회신 기한은 하루 (roles/sales/rules.md)",
        "회신 기한은 사흘 (services/shop/rules.md)",
        "(2026-12-01, card 007, 서비스 shop)",
    ] {
        assert!(found.contains(l), "{l}: {found}");
    }
    assert!(!found.contains("역할 영업"), "{found}");
}

#[test]
fn drafts_and_files_at_the_top_are_never_knowledge() {
    let x = index::build(
        Lang::Ko,
        &files(&[
            ("company/facts.md", "- 배송비: 삼천 원\n"),
            ("drafts/배송비 안내.md", "- 배송비: 초안값 오천 원\n"),
            ("drafts/look/1/배송비.md", "- 배송비: 초안값 육천 원\n"),
            ("배송비 메모.md", "- 배송비: 초안값 칠천 원\n"),
        ]),
        &[],
    );
    let found = x.find(Lang::Ko, &["배송비".to_string()]).join("\n");
    assert!(
        found.contains("삼천 원") && !found.contains("초안값"),
        "{found}"
    );
    let mut job = Query::default();
    job.add_message("배송비 얼마야?");
    let at = x.pick(&job, &Scope::default(), 5000);
    let text: String = at.iter().map(|i| x.items[*i].line() + "\n").collect();
    assert!(
        text.contains("삼천 원") && !text.contains("초안값"),
        "{text}"
    );
}

#[test]
fn a_short_notebook_is_carried_whole() {
    let decisions: String = (0..200)
        .map(|i| {
            format!(
                "- 시험 {i}번 묶음은 돌려 보고 통과한 수를 적는다. 자세한 까닭은 회의에서 정했다\n"
            )
        })
        .collect();
    let decisions = format!("# 0001. 시험\n\n- 상태: 정함\n\n## 정한 것\n\n{decisions}");
    let made = |book: &str| {
        index::build(
            Lang::Ko,
            &files(&[
                ("company/facts.md", book),
                ("company/decisions/0001-test.md", &decisions),
            ]),
            &[],
        )
        .start(
            Lang::Ko,
            &Query::words("시험 한번 다 돌려보고 몇 개 통과인지 알려줘"),
            &Scope::default(),
        )
    };
    let short = "- 마감일: 25일\n- 파이썬 실행 파일: C:\\도구\\python.exe\n";
    let start = made(short);
    assert!(start.over);
    assert!(start.book.text.contains(short), "{}", start.book.text);
    assert!(!start.book.over);
    let carried = start.more.chars().count() + start.book.text.chars().count();
    assert!(carried < index::BUDGET + 500, "{carried}");
    assert!(start.more.contains("시험"));

    let long: String = (0..80)
        .map(|i| format!("- 품목{i}: 천 원짜리 물건\n"))
        .collect();
    let start = made(&format!("{short}{long}"));
    assert!(!start.book.text.contains("품목7:"), "{}", start.book.text);
}

#[test]
fn a_job_dropped_with_a_reason_is_a_decision() {
    let card = |n: &str, last: &str| {
        format!(
            "# {n} 되돌리기를 하루 3번으로 제한\n\n- 서비스 / 기능: shop\n- 상태: 취소\n\n## 기록\n- 2026-12-24: 만들었다.\n{last}\n- 2026-12-25: worktree를 지웠다.\n"
        )
    };
    let why = card(
        "018",
        "- 2026-12-25: 상태 대기 → 취소. 사유: 되돌리기는 늘 무료다. 제한하지 않는다. 승인: 김대표.",
    );
    let bare = card("019", "- 2026-12-25: 상태 대기 → 취소.");
    let en = "# 020 Limit undo\n\n- Status: canceled\n\n## Log\n- 2026-12-25: Status waiting → canceled. Reason: undo stays free. Approved by: Kim.\n";
    let x = index::build(
        Lang::Ko,
        &files(&[
            ("board/cards/018-a.md", &why),
            ("board/cards/019-b.md", &bare),
            ("board/cards/020-c.md", en),
        ]),
        &[],
    );
    assert_eq!(x.items.len(), 2, "{:?}", x.items);
    assert_eq!(x.items[0].kind, Kind::Decision);
    assert_eq!(
        x.items[0].text,
        "되돌리기를 하루 3번으로 제한(카드 018): 하지 않기로 하고 취소함. 까닭: 되돌리기는 늘 무료다. 제한하지 않는다."
    );
    assert_eq!(x.items[0].date, "2026-12-25");
    assert!(x.items[1].text.ends_with("undo stays free."));
    let at = |service: &str| {
        x.start(
            Lang::Ko,
            &Query::words("되돌리기 제한"),
            &Scope {
                service: Some(service.into()),
                ..Default::default()
            },
        )
        .more
    };
    assert!(at("shop").contains("늘 무료다"), "{}", at("shop"));
}

#[test]
fn service_is_guessed_only_when_the_near_lines_agree() {
    let card = |no: u32, service: &str, title: &str| {
        (
            format!("board/cards/{no:03}-x.md"),
            format!(
                "# {no:03} {title}\n\n- 상태: 완료\n- 서비스: {service}\n\n## 기록\n\n- 2026-12-01: 결과 한 줄: {title}\n"
            ),
        )
    };
    let files = [
        card(1, "창고앱", "재고 이동 화면 만들기"),
        card(2, "창고앱", "재고 이동 화면에 품번 보이기"),
        card(3, "창고앱", "재고 이동 화면 배포"),
        card(4, "영업자료", "견적서 양식 고치기"),
        card(5, "영업자료", "견적서 금액 맞추기"),
    ];
    let x = index::build(Lang::Ko, &files, &[]);
    assert_eq!(
        x.service_for("재고 이동 화면 고쳐줘").as_deref(),
        Some("창고앱")
    );
    assert_eq!(x.service_for("견적서 화면과 재고 이동 견적서"), None);
    assert_eq!(x.service_for(""), None);
}

#[test]
fn a_repeated_job_gives_only_its_latest_answer() {
    let long = "새로 온 회사의 자료를 읽고 우리 투자 기준에 맞는지 하나씩 보고 메모를 써줘";
    let card = |n: u32, title: &str, service: &str, day: &str, result: &str| {
        let log = if result.is_empty() {
            "- 2026-12-09: 끝냄".to_string()
        } else {
            format!("- {day}: 결과 한 줄: {result}")
        };
        (
            format!("board/cards/{n:03}-a.md"),
            format!("# {n:03} {title}\n\n- 상태: 완료\n- 서비스: {service}\n\n## 기록\n\n{log}\n"),
        )
    };
    let week = "이번 주에 먼저 챙길 것 세 가지";
    let x = index::build(
        Lang::Ko,
        &[
            card(1, week, "", "2026-12-01", "첫째는 배포 점검"),
            card(2, week, "", "2026-12-08", "첫째는 리뷰 답글"),
            card(3, week, "", "2026-12-08", "첫째는 견적 메일"),
            card(4, week, "", "", ""),
            card(5, week, "shop", "2026-12-02", "첫째는 가격표"),
            card(6, "고쳐줘", "", "2026-12-01", "창 크기 고침"),
            card(7, "고쳐줘", "", "2026-12-02", "단추 색 고침"),
            card(8, &format!("{long} 가나"), "", "2026-12-01", "가나 메모"),
            card(9, &format!("{long} 다라"), "", "2026-12-02", "다라 메모"),
        ],
        &[],
    );
    let now: Vec<u32> = (0..x.items.len())
        .filter(|i| x.current(*i))
        .filter_map(|i| x.items[i].card)
        .collect();
    assert_eq!(now, [3, 4, 5, 6, 7, 8, 9]);
    let found = x
        .find(Lang::Ko, &["이번 주에 먼저 챙길 것".to_string()])
        .join("\n");
    assert!(found.contains("견적 메일"), "{found}");
    assert!(
        found.contains("마지막 답. 같은 일의 옛 답 2개: 002, 001"),
        "{found}"
    );
    assert!(
        !found.contains("리뷰 답글") && !found.contains("배포 점검"),
        "{found}"
    );
    let past = x.find(Lang::Ko, &["먼저 챙길 것 배포 점검".to_string()]);
    let at = |w: &str| past.iter().position(|l| l.contains(w)).expect(w);
    assert_eq!(at("배포 점검"), at("견적 메일") + 1, "{past:?}");
    assert!(
        past[at("배포 점검")].contains("지난 기록")
            && past[at("배포 점검")].contains("옛 답. 같은 일의 마지막 답은 card 003"),
        "{past:?}"
    );
    assert!(!past.join("\n").contains("리뷰 답글"), "{past:?}");
    let all = x.find(Lang::Ko, &[]).join("\n");
    assert!(
        all.contains("리뷰 답글") && all.contains("배포 점검"),
        "{all}"
    );
}

#[test]
fn look_alike_records_do_not_hide_what_was_decided() {
    let mut body = String::new();
    for i in 0..60 {
        body.push_str(&format!(
            "- 손님{i} 캠핑장 자리 예약 겹침: {i}번 자리가 두 번 잡혔다고 함, 전화 예약을 안 적으신 것\n"
        ));
    }
    let decided =
        "---\nkind: decision\n---\n# 자리 확정\n\n- 자리 확정은 서버가 한 번에 하나씩 처리한다\n";
    let x = index::build(
        Lang::Ko,
        &files(&[
            ("company/tried.md", &body),
            ("company/decisions/0001-lock.md", decided),
        ]),
        &[],
    );
    let items = &x.items;
    let is = |k: Kind| (0..items.len()).filter(move |i| items[*i].kind == k);
    let old: Vec<usize> = is(Kind::Tried).collect();
    let decided = is(Kind::Decision).next().expect("정한 것");
    assert_eq!(old.len(), 60);
    let hits: Vec<usize> = old.iter().copied().chain([decided]).collect();
    let got = x.shown(&hits, index::FIND_LINES);
    assert_eq!(got[..index::FIND_LINES], old[..index::FIND_LINES]);
    assert_eq!(got[index::FIND_LINES..], [decided]);
    assert_eq!(x.shown(&hits[..5], index::FIND_LINES), hits[..5]);
}

#[test]
fn shipped_lines_do_not_take_seats_from_company_lines() {
    let shipped = [
        "하루 트리거 횟수: 20",
        "하루 예약 횟수: 20",
        "하루 트리거 비용(USD): 5",
    ];
    for l in shipped {
        assert!(super::weight::from_template(l), "{l}");
    }
    let own: String = (0..10).map(|i| format!("- 물건{i} 값: {i}원\n")).collect();
    let body = format!("- {}\n- 할인은 대표만 정한다\n", shipped.join("\n- "));
    let x = index::build(
        Lang::Ko,
        &files(&[("company/facts.md", &own)]),
        &[rule("company/rules/unattended.md", &body, false)],
    );
    let is = |i: &usize| shipped.contains(&x.items[*i].text.as_str());
    let (basic, own): (Vec<usize>, Vec<usize>) = (0..x.items.len()).partition(|i| is(i));
    assert_eq!((basic.len(), own.len()), (3, 11));
    let hits = [
        vec![own[0], basic[0], basic[1], own[1], own[2], own[3], basic[2]],
        own[4..].to_vec(),
    ]
    .concat();
    let got = x.shown(&hits, 4);
    assert_eq!(got[..6], hits[..6]);
    assert!(!got.contains(&basic[2]));
    let decided = (0..x.items.len()).find(|i| x.items[*i].text.contains("대표만"));
    assert!(got.contains(&decided.expect("더한 규칙")), "{got:?}");
}

#[test]
fn an_index_built_on_the_last_one_is_the_same() {
    let card = |n: u32, what: &str| {
        (
            format!("board/cards/{n:03}-a.md"),
            format!(
                "# {n:03} {what}\n\n- 상태: 완료\n- 서비스: 창고앱\n\n## 기록\n\n- 2026-12-0{}: 결과 한 줄: {what} 끝\n",
                n % 9 + 1
            ),
        )
    };
    let facts = |v: &str| {
        (
            "company/facts.md".to_string(),
            format!("# 수첩\n\n- 환불 기한: {v}\n- 배송: 이틀 (다른 말: 택배, 도착)\n"),
        )
    };
    let week = "이번 주에 먼저 챙길 것 세 가지";
    let first = vec![
        facts("14일"),
        card(1, "견적서 화면"),
        card(2, week),
        card(3, week),
    ];
    let rules = [
        rule(
            "company/rules/work.md",
            "- 견적은 두 사람이 본다\n- 할인은 대표만 정한다\n",
            false,
        ),
        rule("roles/sales/rules.md", "- 답장은 하루 안에 한다\n", false),
    ];
    let mut later = vec![
        facts("30일"),
        (
            "company/changes.md".to_string(),
            "# 바뀐 기록\n\n- 2026-12-09 · 환불 기한: 14일 → 환불 기한: 30일\n".to_string(),
        ),
        (
            "company/tried.md".to_string(),
            "- 할인 행사: 손해였다\n".to_string(),
        ),
        card(1, "견적서 화면"),
        card(3, week),
        card(4, week),
    ];
    let mut other = rules.to_vec();
    other[1].title = "영업의 규칙".into();
    let old = index::build(Lang::Ko, &first, &rules);
    for (files, rules) in [
        (&first, &rules[..]),
        (&later, &other[..]),
        (&later, &rules[..1]),
    ] {
        let new = index::build(Lang::Ko, files, rules);
        let on = index::build_on(Some(&old), Lang::Ko, files, rules, false);
        assert_eq!(format!("{:?}", on.sorted()), format!("{:?}", new.sorted()));
        for w in ["환불 기한", "견적", "챙길 것", "택배", "할인"] {
            assert_eq!(
                on.find(Lang::Ko, &[w.to_string()]),
                new.find(Lang::Ko, &[w.to_string()])
            );
        }
    }
    let step = index::build_on(Some(&old), Lang::Ko, &later, &other, false);
    later.remove(0);
    let on = index::build_on(Some(&step), Lang::Ko, &later, &rules, false);
    let new = index::build(Lang::Ko, &later, &rules);
    assert_eq!(format!("{:?}", on.sorted()), format!("{:?}", new.sorted()));
}

#[test]
fn lines_about_the_asked_name_come_first() {
    let mut body = String::from(
        "- 월간 보고 알림: 아침 9시에 나간다\n- 월간 보고 알림: 글자는 크게\n- 월간 보고 알림: 팀장만 받는다\n",
    );
    for i in 0..60 {
        body.push_str(&format!(
            "- 창고 {i}번: 보내는 시각은 {i}분, 받는 사람은 {i}조\n"
        ));
    }
    let x = index::build(Lang::Ko, &files(&[("company/facts.md", &body)]), &[]);
    let say = |w: &[&str]| {
        x.find(
            Lang::Ko,
            &w.iter().map(|w| w.to_string()).collect::<Vec<_>>(),
        )
    };
    for name in ["월간 보고 알림", "월보알"] {
        let (a, b) = (format!("{name} 보내는 시각"), format!("{name} 받는 사람"));
        let got = say(&[&a, &b, "보내는 시각", "받는 사람"]);
        let first: Vec<&String> = got
            .iter()
            .filter(|l| l.starts_with("- ["))
            .take(3)
            .collect();
        assert!(
            first.iter().all(|l| l.contains("월간 보고 알림")),
            "{got:#?}"
        );
        assert_eq!(
            got.iter().any(|l| l.starts_with("「월보알」")),
            name == "월보알"
        );
        assert!(!got.iter().any(|l| l.contains("한 번도 나오지 않는")));
    }
    let got = say(&["가람물산 보내는 시각", "가람물산 받는 사람"]);
    assert!(
        got.iter()
            .any(|l| l.contains("한 번도 나오지 않는 말: 「가람물산」"))
    );
    let got = say(&["혹시 보내는 시각", "받는 사람"]);
    assert!(!got.iter().any(|l| l.contains("한 번도 나오지 않는")));
}

#[test]
fn a_word_in_pasted_material_is_not_called_unknown() {
    let body: String = (0..30)
        .map(|i| format!("- 창고 {i}번: 요금은 {i}원, 담당은 {i}조\n"))
        .collect();
    let card = "# 024 검토해 줘\n\n- 상태: 완료\n\n## 할 일\n현재 카메라 3대\n== 머리카락 ==\n- 검출률 71%\n\n## 완료 조건\n- [x] 됨\n\n## 기록\n- 2026-12-20: 머리핀 얘기\n";
    let x = index::build(
        Lang::Ko,
        &files(&[
            ("company/facts.md", &body),
            ("board/cards/024-검토해-줘.md", card),
        ]),
        &[],
    );
    let say = |w: &[&str], beside: &[&str]| {
        let own = |v: &[&str]| v.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        x.find_beside(Lang::Ko, &own(w), &own(beside)).join("\n")
    };
    let got = say(&["머리카락 검출률", "머리카락 몇 %"], &[]);
    assert!(!got.contains("한 번도 나오지 않는"), "{got}");
    assert!(got.contains("- 머리카락 / 검출률 71% (card 024)"), "{got}");
    assert!(!got.contains("카메라 3대"), "{got}");
    let none = say(&["가람물산 요금", "가람물산 담당"], &[]);
    assert!(
        none.contains("한 번도 나오지 않는 말: 「가람물산」"),
        "{none}"
    );
    assert!(!none.contains("card show"), "{none}");
    let doc = say(
        &["가람물산 요금", "가람물산 담당"],
        &["    - 가람 물산 요금은 월 9만원"],
    );
    assert!(!doc.contains("한 번도 나오지 않는"), "{doc}");
}

#[test]
fn what_goes_with_a_question_fits_the_question() {
    let mut all = Vec::new();
    for n in 1..=60 {
        all.push((
            format!("board/cards/{n:03}-a.md"),
            format!("# {n:03} 창고 {n}동 점검\n\n- 상태: 완료\n\n## 기록\n\n- 2026-12-01: 결과 한 줄: 창고 {n}동 점검에서 고칠 곳 {n}군데를 찾아 담당에게 넘기고 다음 날짜를 잡음\n"),
        ));
    }
    for n in 1..=40 {
        all.push((
            format!("company/decisions/{n:04}-인력계획.md"),
            format!("# {n:04}. 인력계획 반영\n\n- 날짜: 2026-12-02\n- 상태: 정함\n\n## 정한 것\n\n- 신설 roles/창고{n}/role.md: 창고 {n}동 점검 결과를 챙길 담당이 없음\n"),
        ));
    }
    let x = index::build(Lang::Ko, &all, &[]);
    let start = |q: &str| {
        let mut job = Query::default();
        job.add_message(q);
        let picked = x.pick(&job, &Scope::default(), index::NEAR_MAX);
        let size: usize = picked.iter().map(|i| x.items[*i].size()).sum();
        assert!(size <= index::NEAR_MAX, "{size}");
        let staff = picked
            .iter()
            .filter(|i| x.items[**i].kind == Kind::Decision)
            .count();
        let cards = picked.iter().filter_map(|i| x.items[*i].card).collect();
        (staff, cards)
    };
    let (staff, cards): (usize, Vec<u32>) = start("창고 37동 점검에서 고칠 곳이 몇 군데였지?");
    assert!(cards.contains(&37) && cards.len() > 8, "{cards:?}");
    assert!(staff <= 4, "{staff}");
    let (staff, _) = start("인력계획에서 신설한 담당은 왜 만들었어?");
    assert!((1..=4).contains(&staff), "{staff}");
    let mut job = Query::default();
    job.add_message("창고 37동 점검에서 고칠 곳이 몇 군데였지?");
    let told = "그 줄로 바로 답한다";
    assert!(
        x.start(Lang::Ko, &job, &Scope::default())
            .toc
            .contains(told)
    );
    let few = index::build(Lang::Ko, &all[..3], &[]);
    assert!(
        !few.start(Lang::Ko, &job, &Scope::default())
            .toc
            .contains(told)
    );
}

#[test]
fn notebook_owner_is_shown_and_survives_a_rebuild() {
    let owned = files(&[(
        "company/facts.md",
        "- 배포 마감: 금요일 (누구의 것: 역할 화면)\n- 배포 마감: 수요일 (누구의 것: 역할 서버)\n- 대표 전화: 02-111-2222\n",
    )]);
    let first = index::build(Lang::Ko, &owned, &[]);
    let again = index::build_on(Some(&first), Lang::Ko, &owned, &[], false);
    for x in [&first, &again] {
        assert_eq!(x.items[0].owner.as_deref(), Some("역할 화면"));
        assert_eq!(x.items[1].owner.as_deref(), Some("역할 서버"));
        assert_eq!(x.items[2].owner, None);
        assert_eq!(x.items[0].text, "배포 마감: 금요일");
        let start = x.start(Lang::Ko, &Query::words("배포 마감"), &Scope::default());
        assert!(start.book.text.ends_with(
            "- [수첩 · 역할 화면] 배포 마감: 금요일\n- [수첩 · 역할 서버] 배포 마감: 수요일\n- 대표 전화: 02-111-2222\n"
        ), "{}", start.book.text);
        let found = x.find(Lang::Ko, &["배포 마감".to_string()]).join("\n");
        assert!(
            found.contains("- [수첩 · 역할 화면 · 지금] 배포 마감: 금요일 (company/facts.md)"),
            "{found}"
        );
        assert!(
            found.contains("- [수첩 · 역할 서버 · 지금] 배포 마감: 수요일 (company/facts.md)"),
            "{found}"
        );
    }
    let filled: String = owned[0].1.clone()
        + &(0..30)
            .map(|i| format!("- 항목{i}: 값{i}\n"))
            .collect::<String>();
    let many = index::build(Lang::Ko, &files(&[("company/facts.md", &filled)]), &[]);
    let later = many.later(Lang::Ko, &Query::words("배포 마감"), &Scope::default(), &[]);
    assert!(
        later
            .text
            .contains("- [수첩 · 역할 서버] 배포 마감: 수요일\n"),
        "{}",
        later.text
    );
    let none = first.later(Lang::Ko, &Query::words("서버"), &Scope::default(), &[]);
    assert!(none.text.is_empty(), "{}", none.text);
}

#[test]
fn a_notebook_without_owners_reads_as_before() {
    let x = index::build(
        Lang::Ko,
        &files(&[
            (
                "company/facts.md",
                "- 대표 전화: 02-111-2222 (다른 말: 연락처)\n- 마감: 금요일 (누구의 것: 회사)\n",
            ),
            ("company/tried.md", "- 할인 행사: 손해였다\n"),
        ]),
        &[],
    );
    assert!(x.items.iter().all(|i| i.owner.is_none()));
    let start = x.start(Lang::Ko, &Query::words("전화"), &Scope::default());
    let body = |t: &str| {
        t.split_once('\n')
            .map(|v| v.1.to_string())
            .unwrap_or_default()
    };
    assert_eq!(
        body(&start.book.text),
        "- 대표 전화: 02-111-2222\n- 마감: 금요일 (누구의 것: 회사)\n"
    );
    assert_eq!(body(&start.tried.text), "- 할인 행사: 손해였다\n");
    assert_eq!(
        start.book.shown[0],
        super::facts::mark("대표 전화: 02-111-2222")
    );
    let found = x.find(Lang::Ko, &["대표 전화".to_string()]).join("\n");
    assert!(
        found.contains("- [수첩 · 지금] 대표 전화: 02-111-2222 (company/facts.md)"),
        "{found}"
    );
}

#[test]
fn another_teams_line_is_not_retired_by_a_change() {
    let x = index::build(
        Lang::Ko,
        &files(&[
            (
                "company/facts.md",
                "- 검토 기한: 열흘 뒤 (누구의 것: 역할 화면)\n- 검토 기한: 사흘 뒤 (누구의 것: 역할 서버)\n",
            ),
            (
                "company/changes.md",
                "- 2026-12-01: 검토 기한: 사흘 뒤 → 검토 기한: 열흘 뒤 (김 대리)\n",
            ),
        ]),
        &[],
    );
    assert!(x.current(0) && x.current(1));
}

#[test]
fn a_finished_card_without_a_result_line_is_found_by_its_body() {
    let card = |n: u32, log: &str| {
        (
            format!("board/cards/{n:03}-a.md"),
            format!(
                "# {n:03} 공개 준비\n\n- 상태: 완료\n\n## 할 일\n- 거래처가 보낸 글: 무지개 값은 9만 원이다\n\n## 완료 조건\n- [x] 무지개 단추를 넣는다\n\n## 기록\n{log}\n"
            ),
        )
    };
    let body = "- 2026-05-01: 저작권 이름은 가온물산으로 적기로 했다";
    let x = index::build(Lang::Ko, &[card(7, body)], &[]);
    let find = |x: &index::Index, w: &str| x.find(Lang::Ko, &[w.to_string()]).join("\n");
    let got = find(&x, "저작권 이름");
    assert!(
        got.contains("가온물산") && got.contains("card 007"),
        "{got}"
    );
    let plan = |x: &index::Index| x.items.iter().any(|i| i.text.contains("무지개"));
    assert!(!plan(&x), "조건과 할 일은 한 일이 아니다");
    let done = format!("{body}\n- 2026-05-02: 결과 한 줄: 공개를 마쳤다");
    let x = index::build(Lang::Ko, &[card(8, &done)], &[]);
    assert_eq!(x.items.len(), 1);
}

#[test]
fn a_question_in_another_language_is_told_to_search_again_in_the_records_own() {
    let files = vec![(
        "company/decisions/0001-refund.md".to_string(),
        "# 일하는 규칙\n\n- 손님에게 보내는 글은 담당자가 먼저 읽는다.\n- 환불은 14일 안에 받는다.\n".to_string(),
    )];
    let x = index::build(Lang::Ko, &files, &[]);
    let told = |w: &[&str]| {
        let w: Vec<String> = w.iter().map(|s| s.to_string()).collect();
        x.find(Lang::Ko, &w)
            .iter()
            .any(|l| l.contains("주로 한국어로"))
    };
    for q in [
        "How long do customers have to ask for a refund?",
        "返金はいつまで？",
        "Сколько дней на возврат?",
        "退款期限是多久？",
    ] {
        assert!(told(&[q]), "{q}");
    }
    assert!(!told(&["환불 며칠 안에 돼?"]));
    assert!(!told(&["refund period", "환불 기한"]));
}

#[test]
fn a_plain_question_finds_its_subject_and_the_newest_record_first() {
    let card = |n: u32, who: &str, day: &str, result: &str| {
        (
            format!("board/cards/{n:03}-a.md"),
            format!(
                "# {n:03} {who} 점검\n\n- 상태: 완료\n\n## 기록\n\n- {day}: 결과 한 줄: {who} {result}\n"
            ),
        )
    };
    let mut files = vec![
        card(1, "가람물류", "2026-06-05", "보안 서약서를 다시 받음"),
        card(2, "가람물류", "2026-03-05", "창고 열쇠를 새로 바꿈"),
        card(3, "가람물류", "2026-01-05", "출입 장부를 새로 만듦"),
    ];
    files.extend((4..30).map(|n| {
        let who = format!("다온{n}상사");
        card(n, &who, "2026-03-01", "지난 점검에서 고치게 한 것 없음")
    }));
    let x = index::build(Lang::Ko, &files, &[]);
    let got = x.find(
        Lang::Ko,
        &["가람물류 지난 점검에서 고치게 한 게 뭐였지?".into()],
    );
    let at = |w: &str| got.iter().position(|l| l.contains(w));
    let (new, old, other) = (at("서약서"), at("장부"), at("다온"));
    assert!(new.is_some() && old.is_some() && other.is_some(), "{got:?}");
    assert!(new < old && old < other, "{got:?}");
}
