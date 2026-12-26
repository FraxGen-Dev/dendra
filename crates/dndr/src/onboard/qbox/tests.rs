use super::*;
use crate::onboard::flow::Reply;

fn spec() -> &'static Spec {
    crate::onboard::spec_static().unwrap()
}

fn first(mode: &str, kinds: &[&str]) -> Record {
    let mut f = Flow::first(spec());
    f.ctx.repo_path = r"C:\회사 자료\가나 상회".into();
    while let Some(step) = f.next_step() {
        let Step::Ask(at) = step else {
            panic!("{step:?}")
        };
        let q = f.question(at);
        let r = match q.id.as_str() {
            "company_name" => Reply::Text("가나 상회".into()),
            "people_mode" => Reply::Choice(mode.into(), None),
            "name" => Reply::Text("김 대표".into()),
            "business_line" => Reply::Text("간판과 전단을 만든다".into()),
            "business_kinds" if kinds.is_empty() => Reply::Undecided,
            "business_kinds" => Reply::Multi(kinds.iter().map(|s| s.to_string()).collect()),
            other => panic!("첫 묶음 밖의 질문: {other}"),
        };
        f.answer(&step, r).unwrap();
    }
    Record {
        skeleton: spec().skeleton.clone(),
        skeleton_hash: String::new(),
        dendra: String::new(),
        lang: None,
        created: "2026-12-15".into(),
        updated: None,
        repo_path: f.ctx.repo_path.clone(),
        answers: f.answers,
        who: Default::default(),
        pending: Vec::new(),
        pending_seq: 0,
    }
}

fn val<'a>(a: &'a Answers, id: &str) -> &'a Ans {
    a.get(id).unwrap_or_else(|| panic!("{id} 없음"))
}

#[test]
fn 첫_묶음_밖은_나중_값이나_미정이고_승인자는_추정이_아니다() {
    let r = first("multi", &["frontend"]);
    let a = &r.answers;
    for id in [
        "approver",
        "areas",
        "read_folders",
        "external_exception",
        "delegation",
        "hr_report_to",
    ] {
        assert!(!val(a, id).est, "{id}: {:?}", val(a, id));
        assert!(val(a, id).later, "{id}");
    }
    assert_eq!(val(a, "approver").val, Val::Text("김 대표".into()));
    assert_eq!(val(a, "sys_code_admin").val, Val::Undecided);
    for id in ["doc_language", "tone"] {
        assert!(val(a, id).est && val(a, id).later, "{id}");
    }
    let v = view(spec(), &r);
    assert!(v.open.iter().any(|x| x.id == "people" && x.form == "group"));
    assert!(v.answered.iter().all(|x| x.id != "tone"));
}

#[test]
fn 민감한_종류는_칸과_묶음에서_찾고_모르는_id는_가린다() {
    let s = spec();
    for (id, want) in [
        ("approver", true),
        ("area_approvers.0.approver", true),
        ("sys_mail_access", true),
        ("external_exception", true),
        ("delegation", true),
        ("read_folders", true),
        ("hr_report_to", true),
        ("tone", false),
        ("customers", false),
        ("people.0.contact", false),
        ("sys_code_admin", false),
        ("people", false),
        ("없는 질문", true),
        ("people.01.contact", true),
        ("people.0.없는 칸", true),
        ("now_important", true),
    ] {
        assert_eq!(sensitive(s, id), want, "{id}");
    }
}

#[test]
fn 답을_바꾸면_기대는_값을_다시_채운다() {
    let mut r = first("solo", &["uiux"]);
    assert_eq!(
        val(&r.answers, "sys_code_tool").val,
        Val::Choice {
            id: "none".into(),
            text: "없음".into()
        }
    );
    r.answers = apply(spec(), &r, "business_kinds", "uiux, backend").unwrap();
    assert_eq!(val(&r.answers, "sys_code_tool").val, Val::Undecided);
    assert!(val(&r.answers, "sys_code_tool").later);
    r.answers = apply(spec(), &r, "tone", "존댓말(-습니다)").unwrap();
    r.answers = apply(spec(), &r, "business_kinds", "graphic").unwrap();
    assert!(matches!(&val(&r.answers, "tone").val, Val::Choice { id, .. } if id == "formal"));
    assert!(!val(&r.answers, "tone").later && !val(&r.answers, "tone").est);
    r.answers = apply(spec(), &r, "people.0.contact", "messenger").unwrap();
    let Val::Group(g) = &val(&r.answers, "people").val else {
        panic!()
    };
    assert!(matches!(&g.items[0]["contact"].val, Val::Choice { id, .. } if id == "messenger"));
    assert!(apply(spec(), &r, "people.3.contact", "mail").is_err());
    assert!(apply(spec(), &r, "business_text", "한 줄\n두 줄").is_err());
    assert!(apply(spec(), &r, "services.0.name", "예약").is_err());
}

#[test]
fn 직군은_직접_입력한_글을_받고_한_줄_소개와_함께_하는_일_초안이_된다() {
    let mut r = first("solo", &["frontend", "보드게임 기획"]);
    let Val::Multi(m) = &val(&r.answers, "business_kinds").val else {
        panic!()
    };
    assert_eq!(
        m,
        &[
            ("frontend".to_string(), "프론트엔드".to_string()),
            ("custom".to_string(), "보드게임 기획".to_string())
        ]
    );
    assert!(apply(spec(), &r, "business_kinds", "custom").is_err());
    let a = apply(
        spec(),
        &r,
        "business_kinds",
        "uiux, UI·UX 디자인, 전시, 전시",
    )
    .unwrap();
    assert_eq!(
        val(&a, "business_kinds").val,
        Val::Multi(vec![
            ("uiux".into(), "UI·UX 디자인".into()),
            ("custom".into(), "전시".into())
        ])
    );
    let t = val(&r.answers, "business_text");
    assert!(!t.est && !t.later, "{t:?}");
    assert_eq!(
        t.val,
        Val::Text("간판과 전단을 만든다. 직군은 프론트엔드, 보드게임 기획이다.".into())
    );
    r.answers = apply(spec(), &r, "business_line", "미정").unwrap();
    assert_eq!(
        val(&r.answers, "business_text").val,
        Val::Text("프론트엔드, 보드게임 기획 일을 한다.".into())
    );
    assert!(val(&r.answers, "business_text").est);
    r.answers = apply(spec(), &r, "business_kinds", "미정").unwrap();
    assert_eq!(val(&r.answers, "business_undecided").val, Val::Undecided);
    r.answers = apply(spec(), &r, "business_line", "앱을 만든다.").unwrap();
    assert_eq!(
        val(&r.answers, "business_line").val,
        Val::Text("앱을 만든다".into())
    );
    assert_eq!(
        val(&r.answers, "business_text").val,
        Val::Text("앱을 만든다.".into())
    );
}

#[test]
fn 에이전트의_답이_민감한_칸을_바꾸면_알아낸다() {
    let r = first("solo", &["frontend"]);
    assert!(
        val(&r.answers, "approver").derived,
        "옛 기록은 끌어낸 승인자"
    );
    let after = apply(spec(), &r, "people.0.name", "박 사장").unwrap();
    let changed = sensitive_changes(spec(), &r.answers, &after);
    assert!(changed.iter().any(|c| c == "approver"), "{changed:?}");
    assert!(changed.iter().any(|c| c == "hr_report_to"), "{changed:?}");
    let mut r = r;
    r.answers = crate::onboard::repo::settle_approver(&r.answers);
    let after = apply(spec(), &r, "people.0.name", "박 사장").unwrap();
    assert!(sensitive_changes(spec(), &r.answers, &after).is_empty());
    assert_eq!(val(&after, "approver").val, Val::Text("김 대표".into()));
    let after = apply(spec(), &r, "people_mode", "multi").unwrap();
    assert!(sensitive_changes(spec(), &r.answers, &after).is_empty());
    let after = apply(spec(), &r, "tone", "formal").unwrap();
    assert!(sensitive_changes(spec(), &r.answers, &after).is_empty());
}
