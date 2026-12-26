use super::super::fill::{FillOp, Pick, handle as fill};
use super::*;
use dendra_core::hosting::me::{Me, PersonRole, Source, save};
use serde_json::{Value, json};

fn role(e: &Env, role: PersonRole) {
    save(
        &e.data,
        &Me {
            role,
            source: Source::Clone,
            at: "2026-12-26T00:00:00Z".into(),
        },
    )
    .unwrap();
}

fn b64(bytes: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let v = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for k in 0..4 {
            if k <= c.len() {
                out.push(T[(v >> (18 - 6 * k)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn item_of(kind: &str, name: &str, value: &str, quote: &str) -> Value {
    json!({ "kind": kind, "name": name, "value": value, "quote": quote })
}

fn answers(e: &Env, items: &[Value]) {
    *e.seen.reply.lock().unwrap() = (
        format!("```dendra-fill\n{}\n```", json!({ "items": items })),
        "completed".into(),
        false,
    );
}

fn add(e: &Env, name: &str, text: &str) -> Value {
    fill(
        &e.s,
        FillOp::Add {
            name: name.into(),
            data: b64(text.as_bytes()),
        },
    )
    .unwrap()
}

fn read_all(e: &Env) -> Value {
    fill(&e.s, FillOp::Start).unwrap();
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        let v = fill(&e.s, FillOp::View).unwrap();
        if v["docs"]
            .as_array()
            .unwrap()
            .iter()
            .all(|d| d["reading"] == false)
        {
            return v;
        }
        assert!(Instant::now() < until, "{v}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn cands(v: &Value) -> &Vec<Value> {
    v["candidates"].as_array().unwrap()
}

fn cand<'a>(v: &'a Value, value: &str) -> &'a Value {
    cands(v)
        .iter()
        .find(|c| c["value"] == value)
        .unwrap_or_else(|| panic!("{value}: {v}"))
}

fn pick(c: &Value, replace: bool, confirm: Option<&str>) -> Pick {
    serde_json::from_value(json!({
        "id": c["id"], "old": c["old"], "replace": replace, "confirm": confirm,
    }))
    .unwrap()
}

fn put(e: &Env, picks: Vec<Pick>) -> Value {
    fill(&e.s, FillOp::Put { picks, by: None }).unwrap()
}

fn temp_files(e: &Env) -> usize {
    std::fs::read_dir(e.data.join("fill")).map_or(0, |d| d.count())
}

const DOC: &str = "기본 배송비는 3,000원입니다.\n환불은 상품을 받은 뒤 7일 안에 받습니다.\n\
                   고객에게는 늘 존댓말을 씁니다.\n관리자 비밀번호: hunter2024!\n";

fn three() -> Vec<Value> {
    vec![
        item_of("fact", "배송비", "3000원", "기본 배송비는 3,000원입니다."),
        item_of(
            "decision",
            "환불 기간",
            "받은 뒤 7일 안에 환불",
            "환불은 상품을 받은 뒤 7일 안에 받습니다.",
        ),
        item_of(
            "rule",
            "말투",
            "고객에게는 늘 존댓말을 씁니다",
            "고객에게는 늘 존댓말을 씁니다.",
        ),
    ]
}

#[test]
fn 도구_없이_읽고_고른_것만_넣는다() {
    let e = env("문서");
    let head = head_of(&e);
    let v = add(&e, r"C:\어디\가게 안내 2026.txt", DOC);
    assert_eq!(v["docs"][0]["name"], "가게 안내 2026.txt");
    assert_eq!(v["docs"][0]["secrets"], 1);
    assert!(v["estimate"]["usd"].as_f64().unwrap() > 0.0);
    assert_eq!(temp_files(&e), 1);
    let kept = std::fs::read_to_string(
        std::fs::read_dir(e.data.join("fill"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path(),
    )
    .unwrap();
    assert!(!kept.contains("hunter"), "{kept}");
    assert_eq!(e.seen.opens.load(Ordering::SeqCst), 0);

    answers(&e, &three());
    let v = read_all(&e);
    assert_eq!(cands(&v).len(), 3, "{v}");
    assert_eq!(head_of(&e), head);
    assert_eq!(temp_files(&e), 0);
    let opts = e.seen.options.lock().unwrap().pop().unwrap();
    assert_eq!(opts.tools.as_deref(), Some(""));
    assert!(opts.data_only.is_some());
    let p = e.seen.profiles.lock().unwrap().pop().unwrap();
    assert!(p.mcp_config_file.is_none() && p.plugin_dirs.is_empty() && p.turn_note.is_none());
    assert!(p.append_prompt_file.is_none() && p.no_project);
    assert!(p.disallowed_tools.iter().any(|t| t == "mcp__*"));
    assert!(
        e.seen
            .sent
            .lock()
            .unwrap()
            .iter()
            .all(|m| !m.contains("hunter"))
    );
    let rows = ledger(&e);
    assert!(!rows.is_empty());
    for r in &rows {
        let full = e.s.store().ledger_entry(r.id).unwrap().unwrap();
        let all = format!("{full:?}");
        assert!(
            !all.contains("배송비는") && !all.contains("dendra-fill"),
            "{all}"
        );
    }

    let word = crate::web::approve::confirm_word();
    let picks = cands(&v)
        .iter()
        .map(|c| pick(c, false, Some(word)))
        .collect();
    let v = put(&e, picks);
    assert!(cands(&v).is_empty(), "{v}");
    assert!(v["docs"].as_array().unwrap().is_empty(), "{v}");
    assert!(read(&e, "company/facts.md").contains("- 배송비: 3000원"));
    assert!(read(&e, "company/style/README.md").contains("- 고객에게는 늘 존댓말을 씁니다"));
    let idx = dendra_core::personal::index::of(&e.repo).unwrap();
    let found = idx
        .find(dendra_core::lang::Lang::Ko, &["환불".to_string()])
        .join("\n");
    assert!(found.contains("받은 뒤 7일 안에 환불"), "{found}");
    assert!(dendra_core::personal::facts::committed(&e.repo).contains("배송비: 3000원"));
    let st = state(&e);
    let it = st.items.iter().find(|i| i.kind == "decision_add").unwrap();
    let file = it.paths[0].clone();
    assert!(e.repo.join(&file).exists(), "{file}");
    op(
        &e,
        CuratorOp::Undo {
            id: it.id,
            by: None,
        },
    );
    assert!(!e.repo.join(&file).exists(), "{file}");
}

#[test]
fn 이미_있는_값과_다르면_나란히_보이고_고르기_전에는_그대로다() {
    let e = env("다른 값");
    commit_file(
        &e,
        "company/facts.md",
        "# 수첩\n\n- 배송비: 2500원\n- 반품 주소: 서울 1번지\n",
        "수첩",
    );
    add(
        &e,
        "안내.txt",
        "배송비는 3000원이다. 반품 주소는 서울 1번지다.\n",
    );
    answers(
        &e,
        &[
            item_of("fact", "배송비", "3000원", "배송비는 3000원이다."),
            item_of(
                "fact",
                "반품 주소",
                "서울 1번지",
                "반품 주소는 서울 1번지다.",
            ),
        ],
    );
    let v = read_all(&e);
    assert_eq!(cands(&v).len(), 1, "{v}");
    let c = cand(&v, "3000원").clone();
    assert_eq!(c["old"], "배송비: 2500원");
    assert_eq!(c["can_both"], false);
    assert!(read(&e, "company/facts.md").contains("2500원"));
    let v = put(&e, vec![pick(&c, false, None)]);
    assert_eq!(cands(&v).len(), 1, "{v}");
    let mut stale = pick(&c, true, None);
    stale.old = Some("배송비: 1원".into());
    put(&e, vec![stale]);
    assert!(read(&e, "company/facts.md").contains("2500원"));
    put(&e, vec![pick(&c, true, None)]);
    let facts = read(&e, "company/facts.md");
    assert!(
        facts.contains("- 배송비: 3000원") && !facts.contains("2500원"),
        "{facts}"
    );
}

#[test]
fn 갈래가_달라도_바뀐_값이면_옛_줄과_나란히_보이고_함께_바뀐다() {
    let e = env("다른 갈래");
    commit_file(
        &e,
        "company/facts.md",
        "# 수첩\n\n- 예약 여는 기간: 60일 앞까지\n- 사무실 층: 4층\n",
        "수첩",
    );
    commit_file(
        &e,
        "company/rules/work.md",
        "---\nkind: rule\nrequired: false\n---\n# 일하는 기준\n\n- 영수증은 쓴 날로부터 7일 안에 올린다.\n- 회식은 달에 한 번이다.\n",
        "규칙",
    );
    let (a, b, c) = (
        "예약은 90일 앞까지 연다.",
        "영수증은 쓴 날로부터 14일 안에 올린다.",
        "회의실은 30분 단위로 예약한다.",
    );
    add(&e, "바뀐 것.txt", &format!("{a}\n{b}\n{c}\n"));
    answers(
        &e,
        &[
            item_of("decision", "예약 여는 기간 변경", a, a),
            item_of("fact", "영수증 마감", "쓴 날로부터 14일 안", b),
            item_of("decision", "회의실", c, c),
        ],
    );
    let v = read_all(&e);
    let day = cand(&v, a).clone();
    assert_eq!(day["old"], "예약 여는 기간: 60일 앞까지", "{v}");
    assert_eq!(
        (&day["can_replace"], &day["can_both"]),
        (&json!(true), &json!(true))
    );
    let slip = cand(&v, "쓴 날로부터 14일 안").clone();
    assert_eq!(slip["old"], "영수증은 쓴 날로부터 7일 안에 올린다.", "{v}");
    assert!(cand(&v, c)["old"].is_null(), "{v}");
    let v = put(&e, vec![pick(&day, true, None), pick(&slip, true, None)]);
    assert_eq!(cands(&v).len(), 1, "{v}");
    let facts = read(&e, "company/facts.md");
    assert!(
        !facts.contains("60일") && facts.contains("- 사무실 층: 4층"),
        "{facts}"
    );
    let rules = read(&e, "company/rules/work.md");
    assert!(
        rules.contains("- 영수증 마감: 쓴 날로부터 14일 안")
            && !rules.contains("7일")
            && rules.contains("회식은"),
        "{rules}"
    );
    let kept = std::fs::read_dir(e.repo.join("company/decisions"))
        .unwrap()
        .flatten()
        .any(|f| std::fs::read_to_string(f.path()).is_ok_and(|t| t.contains(a)));
    assert!(kept);
}

#[test]
fn 모델이_견준_줄은_바뀐_부분만_고친다() {
    let e = env("견주기");
    commit_file(
        &e,
        "company/facts.md",
        "# 수첩\n\n- 시작 요금: 월 19,000원, 연 190,000원\n- 급여일: 매달 10일\n- 회식: 달에 한 번\n",
        "수첩",
    );
    commit_file(
        &e,
        "company/rules/work.md",
        "---\nkind: rule\nrequired: false\n---\n# 일하는 기준\n\n- 월급은 10일에 보낸다.\n",
        "규칙",
    );
    let (a, b, c) = (
        "가장 작은 상품은 다달이 21,000원을 받는다.",
        "봉급은 25일에 들어온다.",
        "모임은 한 달에 한 번이다.",
    );
    add(&e, "바뀐 것.txt", &format!("{a}\n{b}\n{c}\n"));
    let items = json!({ "items": [
        item_of("fact", "작은 상품 값", "다달이 21,000원", a),
        item_of("fact", "봉급", "25일", b),
        item_of("fact", "모임", "한 달에 한 번", c),
    ] });
    let near = |lines: &str| {
        format!(
            "```dendra-fill\n{items}\n```\n```dendra-near\n{{\"changed\": [{lines}], \"same\": [[3, 3]]}}\n```"
        )
    };
    *e.seen.reply.lock().unwrap() = (
        near(
            r#"{"new": 1, "old": 1, "line": "시작 요금: 월 21,000원, 연 190,000원"},
               {"new": 1, "old": 2, "line": "급여일: 매달 21,000원"},
               {"new": 2, "old": 2, "line": "급여일: 매달 25일"}, {"new": 2, "old": 9999, "line": "x"}"#,
        ),
        "completed".into(),
        false,
    );
    let v = read_all(&e);
    let sent = e.seen.sent.lock().unwrap().clone();
    let asked = sent.iter().find(|s| s.contains("<dendra-known>")).unwrap();
    assert!(
        asked.contains("1. 시작 요금: 월 19,000원") && asked.contains("월급은 10일에"),
        "{asked}"
    );
    let small = cand(&v, "다달이 21,000원").clone();
    assert_eq!(
        small["olds"][0]["line"], "시작 요금: 월 21,000원, 연 190,000원",
        "{v}"
    );
    let pay = cand(&v, "25일").clone();
    assert_eq!(pay["olds"].as_array().unwrap().len(), 1, "{v}");
    let same = cand(&v, "한 달에 한 번");
    assert_eq!(
        (&same["alike"], &same["can_replace"]),
        (&json!(true), &json!(false)),
        "{v}"
    );
    let mut one = pick(&small, true, None);
    one.only = Some(vec!["시작 요금: 월 19,000원, 연 190,000원".into()]);
    let v = put(&e, vec![one, pick(&pay, true, None)]);
    assert_eq!(cands(&v).len(), 1, "{v}");
    let facts = read(&e, "company/facts.md");
    assert!(
        facts.contains("- 시작 요금: 월 21,000원, 연 190,000원\n- 급여일: 매달 25일\n- 회식")
            && !facts.contains("작은 상품"),
        "{facts}"
    );
}

#[test]
fn 그리는_사이에_견준_답도_보인다() {
    let e = env("그리는 사이");
    commit_file(
        &e,
        "company/facts.md",
        "# 수첩\n\n- 시작 요금: 월 19,000원\n",
        "수첩",
    );
    let key = format!(
        "curator_fill:{}",
        e.s.knowledge_repo().unwrap().unwrap().display()
    );
    let state = |weighed: Value| {
        json!({ "next": 2, "cands": [{ "id": 2, "doc": 1, "weighed": weighed,
            "found": { "kind": "fact", "name": "작은 상품 값", "value": "다달이 21,000원", "quote": "작은 상품은 다달이 21,000원." } }],
            "docs": [{ "id": 1, "name": "a.txt", "chars": 1, "chunks": 1, "done": [0], "failed": [], "reading": false,
                "secrets": 0, "dropped": 0, "cost": 0.0, "streak": 0, "note": "" }] })
        .to_string()
    };
    e.s.store().set_setting(&key, &state(Value::Null)).unwrap();
    let after = state(json!({
        "changed": [["시작 요금: 월 19,000원", "시작 요금: 월 21,000원"]], "same": null, "clash": []
    }));
    let s = e.s.clone();
    super::super::fill::MEANWHILE.set(Some(Box::new(move || {
        s.store().set_setting(&key, &after).unwrap();
    })));
    let v = fill(&e.s, FillOp::View).unwrap();
    assert_eq!(
        cand(&v, "다달이 21,000원")["olds"][0]["line"],
        "시작 요금: 월 21,000원",
        "{v}"
    );
}

#[test]
fn 처음부터_있던_줄은_견주지_않는다() {
    let e = env("안내");
    commit_file(
        &e,
        "company/facts.md",
        "# 수첩\n\n- 배송비: 2500원\n",
        "수첩",
    );
    let said = "택배 값은 3000원이다.";
    add(&e, "a.txt", &format!("{said}\n"));
    answers(&e, &[item_of("fact", "택배 값", "3000원", said)]);
    read_all(&e);
    let sent = e.seen.sent.lock().unwrap().clone();
    let asked = sent
        .iter()
        .find_map(|s| s.split_once("<dendra-known>\n"))
        .unwrap()
        .1;
    let lines = asked.split("</dendra-known>").next().unwrap();
    assert!(
        lines.starts_with("1. 배송비: 2500원\n") && lines.lines().count() < 12,
        "{lines}"
    );
}

#[test]
fn 견주지_못하면_알리고_낱말로_본다() {
    let e = env("견줌 실패");
    commit_file(
        &e,
        "company/facts.md",
        "# 수첩\n\n- 배송비: 2500원\n",
        "수첩",
    );
    add(&e, "a.txt", "배송비는 3000원이다.\n");
    answers(
        &e,
        &[item_of("fact", "배송비", "3000원", "배송비는 3000원이다.")],
    );
    let v = read_all(&e);
    assert!(
        v["docs"][0]["note"]
            .as_str()
            .unwrap()
            .contains("견주지 못한"),
        "{v}"
    );
    assert_eq!(v["docs"][0]["waiting"], false, "{v}");
    assert_eq!(cand(&v, "3000원")["old"], "배송비: 2500원");
}

#[test]
fn 문서끼리_다르면_하나를_고르고_직원은_넣지_못한다() {
    let e = env("어긋남");
    add(&e, "옛 표.txt", "배송비는 2500원이다.\n");
    answers(
        &e,
        &[item_of("fact", "배송비", "2500원", "배송비는 2500원이다.")],
    );
    read_all(&e);
    add(&e, "새 표.txt", "배송비는 3000원이다.\n");
    answers(
        &e,
        &[item_of("fact", "배송비", "3000원", "배송비는 3000원이다.")],
    );
    let v = read_all(&e);
    assert_eq!(cands(&v).len(), 2, "{v}");
    let c = cand(&v, "3000원").clone();
    assert_eq!(c["clash"][0], cand(&v, "2500원")["id"]);

    role(&e, PersonRole::Staff);
    let head = head_of(&e);
    let opens = e.seen.opens.load(Ordering::SeqCst);
    for op in [
        FillOp::Add {
            name: String::new(),
            data: b64("점심은 12시다.".as_bytes()),
        },
        FillOp::Start,
        FillOp::Put {
            picks: vec![pick(&c, false, None)],
            by: None,
        },
    ] {
        let r = fill(&e.s, op);
        assert!(r.is_err(), "{r:?}");
    }
    assert_eq!(head_of(&e), head);
    assert_eq!(e.seen.opens.load(Ordering::SeqCst), opens);
    assert_eq!(fill(&e.s, FillOp::View).unwrap()["staff"], true);
    role(&e, PersonRole::Approver);

    let v = put(&e, vec![pick(&c, false, None)]);
    assert!(cands(&v).is_empty(), "{v}");
    assert!(read(&e, "company/facts.md").contains("- 배송비: 3000원"));
}

#[test]
fn 돈에_닿는_규칙은_수락을_쳐야_들어간다() {
    let e = env("수락");
    let line = "환불 금액은 담당자 승인을 받는다";
    add(&e, "a.txt", &format!("{line}.\n"));
    answers(&e, &[item_of("rule", "환불", line, line)]);
    let v = read_all(&e);
    let c = cand(&v, line).clone();
    assert_eq!(c["word"], true);
    let head = head_of(&e);
    put(&e, vec![pick(&c, false, None)]);
    assert_eq!(head_of(&e), head);
    assert!(state(&e).items.iter().all(|i| i.state != "confirm"));
    put(
        &e,
        vec![pick(&c, false, Some(crate::web::approve::confirm_word()))],
    );
    assert_ne!(head_of(&e), head);
}

#[test]
fn 여러_문서를_넣어도_한_번에_끝까지_읽는다() {
    let e = env("여럿");
    for n in 0..6 {
        add(&e, &format!("{n}.txt"), &format!("점심은 {n}시다.\n"));
    }
    answers(&e, &[]);
    let v = read_all(&e);
    for d in v["docs"].as_array().unwrap() {
        assert_eq!(
            (&d["done"], &d["waiting"]),
            (&json!(1), &json!(false)),
            "{v}"
        );
    }
    assert!(v["estimate"].is_null(), "{v}");
}

#[test]
fn 읽지_못한_것은_남기고_꺼졌던_자리는_치운다() {
    let e = env("다시");
    add(&e, "a.txt", "점심은 12시다.\n");
    *e.seen.reply.lock().unwrap() = ("블록 없음".into(), "completed".into(), false);
    let v = read_all(&e);
    assert_eq!(v["docs"][0]["failed"], 1, "{v}");
    assert_eq!(v["docs"][0]["waiting"], true);
    assert_eq!(temp_files(&e), 1);
    let mine = std::fs::read_dir(e.data.join("fill"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    let name = mine.file_name().to_string_lossy().into_owned();
    let head = name.split('-').next().unwrap();
    std::fs::write(e.data.join("fill").join(format!("{head}-99.json")), "[]").unwrap();
    let key = format!(
        "curator_fill:{}",
        e.s.knowledge_repo().unwrap().unwrap().display()
    );
    let st = e.s.store().setting(&key).unwrap().unwrap();
    e.s.store()
        .set_setting(&key, &st.replace("\"reading\":false", "\"reading\":true"))
        .unwrap();
    let v = fill(&e.s, FillOp::View).unwrap();
    assert_eq!(v["docs"][0]["reading"], false, "{v}");
    assert_eq!(temp_files(&e), 1);
    answers(&e, &[item_of("fact", "점심", "12시", "점심은 12시다.")]);
    let v = read_all(&e);
    assert_eq!(cands(&v).len(), 1, "{v}");
    assert_eq!(temp_files(&e), 0);
    let id = v["docs"][0]["id"].as_u64().unwrap() as u32;
    let v = fill(&e.s, FillOp::Drop { doc: id }).unwrap();
    assert!(v["docs"].as_array().unwrap().is_empty() && cands(&v).is_empty());
}

#[test]
fn 고친_이름과_값도_다시_견주고_비밀을_본다() {
    let e = env("고쳐 넣기");
    commit_file(
        &e,
        "company/facts.md",
        "# 수첩\n\n- 반품비: 5000원\n",
        "수첩",
    );
    add(
        &e,
        "a.txt",
        "배송비는 3000원이다. 점심은 12시다. 고객에게는 늘 존댓말을 씁니다.\n",
    );
    answers(
        &e,
        &[
            item_of("fact", "배송비", "3000원", "배송비는 3000원이다."),
            item_of("fact", "점심", "12시", "점심은 12시다."),
            item_of(
                "rule",
                "말투",
                "고객에게는 늘 존댓말을 씁니다",
                "고객에게는 늘 존댓말을 씁니다.",
            ),
        ],
    );
    let v = read_all(&e);
    let edited = |value: &str, name: &str, to: &str| {
        let mut p = pick(
            cand(&v, value),
            false,
            Some(crate::web::approve::confirm_word()),
        );
        p.name = Some(name.into());
        p.value = Some(to.into());
        p
    };
    let head = head_of(&e);
    let v2 = put(&e, vec![edited("3000원", "반품비", "3000원")]);
    assert!(v2["notes"].to_string().contains("반품비: 5000원"), "{v2}");
    put(&e, vec![edited("12시", "와이파이 비밀번호", "hunter2024")]);
    put(
        &e,
        vec![edited(
            "고객에게는 늘 존댓말을 씁니다",
            "말투",
            "관리자 비밀번호는 hunter2024 입니다",
        )],
    );
    assert_eq!(head_of(&e), head);
    put(
        &e,
        vec![
            edited("3000원", "새 값", "3000원"),
            edited("12시", "새 값", "12시"),
        ],
    );
    let facts = read(&e, "company/facts.md");
    assert_eq!(facts.matches("- 새 값:").count(), 1, "{facts}");
    assert!(facts.contains("- 반품비: 5000원"), "{facts}");
}

#[test]
fn 저장소가_바뀐_뒤에_온_답은_버린다() {
    let e = env("바뀜");
    add(&e, "a.txt", "점심은 12시다.\n");
    let before = fill(&e.s, FillOp::View).unwrap();
    let by = crate::session::RunBy {
        cause: "person",
        cause_ref: Some("문서 읽기:0000000000000000-1:0".into()),
        auth: dendra_core::adapter::AuthWant::Inherit,
        requester: None,
        via: Vec::new(),
        slot: None,
        tree: None,
    };
    crate::curator::fill::after(&e.s, 0, &Err("x".into()), &by);
    assert_eq!(fill(&e.s, FillOp::View).unwrap()["docs"], before["docs"]);
}

#[test]
#[ignore = "크게 만들어 재는 것. N으로 후보 수를 준다"]
fn 보기_재기() {
    let n: u32 = std::env::var("N")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(3000);
    let e = env("재기");
    let word = |k: u32, salt: u32| -> String {
        let x = k.wrapping_mul(2_654_435_761).wrapping_add(salt);
        (0..3)
            .map(|i| char::from_u32(0xAC00 + ((x >> (i * 9)) % 500) * 20).unwrap())
            .collect()
    };
    let name = |k: u32| format!("{} {}", word(k, 1), word(k, 7));
    let lines: String = (0..5000)
        .map(|k| format!("- {}: {}원\n", name(k), k + 10))
        .collect();
    commit_file(
        &e,
        "company/facts.md",
        &format!("# 수첩\n\n{lines}"),
        "수첩",
    );
    let made: Vec<Value> = (0..n)
        .map(|i| {
            let k = if i % 2 == 0 { i } else { 100_000 + i };
            json!({ "id": i + 1, "doc": 1, "found": { "kind": "fact", "name": name(k), "value": "7원", "quote": "7원입니다." } })
        })
        .collect();
    let st = json!({ "next": n + 1, "cands": made, "docs": [{ "id": 1, "name": "a.txt", "chars": 1, "chunks": 1, "done": [0], "failed": [], "reading": false, "secrets": 0, "dropped": 0, "cost": 0.0, "streak": 0, "note": "" }] });
    let key = format!(
        "curator_fill:{}",
        e.s.knowledge_repo().unwrap().unwrap().display()
    );
    e.s.store().set_setting(&key, &st.to_string()).unwrap();
    for turn in 1..=3 {
        let at = Instant::now();
        let v = fill(&e.s, FillOp::View).unwrap();
        println!(
            "MEASURE view {turn}: {:?} cands {}",
            at.elapsed(),
            cands(&v).len()
        );
    }
}

#[test]
#[ignore = "DENDRA_BIG을 주고 손으로 돌린다"]
fn 추린_줄_재기() {
    let text = std::fs::read_to_string(std::env::var("DENDRA_BIG").unwrap()).unwrap();
    let v: Value = serde_json::from_str(&text).unwrap();
    let e = env("추림");
    let known: Vec<&str> = v["known"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap())
        .collect();
    let body: String = known.iter().map(|l| format!("- {l}\n")).collect();
    commit_file(
        &e,
        "company/rules/work.md",
        &format!("---\nkind: rule\nrequired: false\n---\n# 기준\n\n{body}"),
        "많은 줄",
    );
    let news: Vec<(String, String)> = v["cands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["name"].as_str().unwrap().into(),
                c["value"].as_str().unwrap().into(),
            )
        })
        .collect();
    let (mut hit, mut all, mut shown) = (0, 0, 0);
    let at = Instant::now();
    let lists = crate::curator::fill::shortlist_for_measure(&e.repo, &news);
    for (i, c) in v["cands"].as_array().unwrap().iter().enumerate() {
        let list = &lists[i / 40];
        shown = shown.max(list.len());
        let truth = c["truth"].as_array().unwrap();
        if truth.is_empty() {
            continue;
        }
        all += 1;
        if truth.iter().any(|t| {
            list.iter()
                .any(|l| l == known[t.as_u64().unwrap() as usize])
        }) {
            hit += 1;
        } else {
            println!(
                "없음 | {} | {}",
                news[i].1,
                known[truth[0].as_u64().unwrap() as usize]
            );
        }
    }
    println!(
        "아는 줄 {} | 바뀐 것 {all} 가운데 {hit} | 보인 줄 {shown} | {:?}",
        known.len(),
        at.elapsed()
    );
}
