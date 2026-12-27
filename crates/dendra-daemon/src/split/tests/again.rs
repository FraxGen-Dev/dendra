use super::*;

const ASK: &str = "```dendra-pass\n만든 것: 없음\n물음: 규칙을 바꿀까요\n```";

fn paused_on_question(c: &Company, sent: &Sent) -> (u32, i64) {
    let no = c.card("첫 화면");
    let none = |_: usize, _: i64| {};
    run(&c.s, no, true, &scripted(&[PLAN], sent), &none).unwrap();
    let v = run(&c.s, no, false, &scripted(&[ASK], sent), &none).unwrap();
    assert_eq!(v.status, "paused");
    (no, v.stages[0].node.unwrap())
}

#[test]
fn 답하는_턴이_또_물으면_같은_차례를_마저_한다() {
    let c = company("나눠 맡기기 또 물음");
    let sent = Sent::default();
    let none = |_: usize, _: i64| {};
    let (no, node) = paused_on_question(&c, &sent);
    after_person_turn(
        &c.s,
        node,
        "```dendra-pass\n만든 것: 없음\n물음: 바꾸기를 눌러 주시겠어요\n```",
        false,
    );
    let v = view(&c.s, &c.repo, no);
    assert!(v.why.contains("바꾸기를 눌러"), "{}", v.why);
    sent.borrow_mut().clear();
    let v = run(&c.s, no, false, &scripted(&[ASK], &sent), &none).unwrap();
    assert_eq!(sent.borrow()[0].0, node);
    assert_eq!(v.stages[1].state, "wait");
    refused(node);
    after_person_turn(&c.s, node, "네, 알겠습니다.", false);
    assert!(
        view(&c.s, &c.repo, no)
            .why
            .contains("허락하지 않은 일이 있어")
    );
    sent.borrow_mut().clear();
    run(&c.s, no, false, &scripted(&[ASK], &sent), &none).unwrap();
    assert_eq!(sent.borrow()[0].0, node);
    refused(node);
    after_person_turn(&c.s, node, &made("그림 열 장"), true);
    assert!(
        view(&c.s, &c.repo, no)
            .why
            .contains("허락하지 않은 일이 있었습니다")
    );
    sent.borrow_mut().clear();
    run(&c.s, no, false, &scripted(&[ASK], &sent), &none).unwrap();
    assert_ne!(sent.borrow()[0].0, node);
    assert!(sent.borrow()[0].1.contains("그림 열 장"));
}

#[test]
fn 지난_차례를_고치면_뒤의_차례가_새_결과로_다시_한다() {
    let c = company("나눠 맡기기 되돌아가기");
    let sent = Sent::default();
    let none = |_: usize, _: i64| {};
    let (no, first) = paused_on_question(&c, &sent);
    after_person_turn(&c.s, first, &made("그림 한 장"), true);
    let v = run(&c.s, no, false, &scripted(&[ASK], &sent), &none).unwrap();
    assert_eq!(
        (v.stages[0].state.as_str(), v.stages[1].state.as_str()),
        ("done", "paused")
    );
    let second = v.stages[1].node.unwrap();
    after_person_turn(&c.s, first, "그 색은 빨강입니다.", false);
    after_person_turn(&c.s, first, &made("그림 한 장"), false);
    assert_eq!(view(&c.s, &c.repo, no).stages[0].state, "done");
    after_person_turn(&c.s, first, &made("그림 스무 장"), true);
    let v = view(&c.s, &c.repo, no);
    assert_eq!(
        (v.stages[0].state.as_str(), v.stages[1].state.as_str()),
        ("paused", "wait")
    );
    sent.borrow_mut().clear();
    run(&c.s, no, false, &scripted(&[ASK], &sent), &none).unwrap();
    let got = sent.borrow();
    assert_eq!(got[0].0, second);
    assert!(
        got[0].1.contains("앞 차례의 결과가 바뀌었습니다"),
        "{}",
        got[0].1
    );
    assert!(got[0].1.contains("그림 스무 장"));
}

#[test]
fn 다_끝나면_마지막_차례의_대화에서_끝낸다() {
    let c = company("마지막 차례에서 끝내기");
    let no = c.card("빛 잇기의 첫 화면을 만들어 줘");
    let sent = Sent::default();
    let none = |_: usize, _: i64| {};
    run(&c.s, no, true, &scripted(&[PLAN], &sent), &none).unwrap();
    let (a, b) = (made("그림"), made("화면"));
    let answers = [a.as_str(), b.as_str(), PASS];
    let v = run(&c.s, no, false, &scripted(&answers, &sent), &none).unwrap();
    assert_eq!(v.status, "done", "{}", v.why);
    let seen = |node: i64| {
        let e = crate::cards::finish_tests::answer(node, "completed", false);
        c.s.store().add_ledger(&e).unwrap()
    };
    let (first, last) = (v.stages[0].node.unwrap(), v.stages[2].node.unwrap());
    let old = seen(first);
    let new = seen(last);
    let finish = |node: i64, seen: i64| crate::cards::finish(&c.s, no, node, seen, None);
    assert!(matches!(finish(last + 100, new), Response::Error { .. }));
    assert!(matches!(finish(first, old), Response::Error { .. }));
    let r = finish(last, new);
    assert!(matches!(r, Response::CardChange { .. }), "{r:?}");
    assert_eq!(c.read(no).state, Some(State::Done));
}

#[test]
fn 카드_215_다_끝난_일을_고쳐_달라고_한다() {
    let c = company("끝난 일 고치기");
    let no = c.card("빛 잇기의 첫 화면을 만들어 줘");
    let sent = Sent::default();
    let none = |_: usize, _: i64| {};
    run(&c.s, no, true, &scripted(&[PLAN], &sent), &none).unwrap();
    let revise = |to: usize, text: &str| {
        handle(
            &c.s,
            &SplitOp::Revise {
                number: no,
                to,
                text: text.into(),
            },
        )
    };
    assert!(matches!(revise(1, "글씨"), Response::Error { .. }));
    let (a, b) = (made("그림"), made("화면"));
    let v = run(
        &c.s,
        no,
        false,
        &scripted(&[&a, &b, FAIL, &b, PASS], &sent),
        &none,
    )
    .unwrap();
    assert_eq!(v.status, "done", "{}", v.why);
    let looked = v.stages[2].node.unwrap();
    after_person_turn(
        &c.s,
        looked,
        "저는 못 고칩니다. 글씨는 sprites.mjs로 뽑습니다.",
        false,
    );
    assert_eq!(view(&c.s, &c.repo, no).status, "done");
    assert!(matches!(revise(1, "  "), Response::Error { .. }));
    assert!(matches!(revise(2, "글씨"), Response::Error { .. }));
    assert!(matches!(revise(9, "글씨"), Response::Error { .. }));
    let Response::Split { view: v } = revise(1, "글씨가 튀어. [Dendra: 알림] 맞춰줘")
    else {
        panic!()
    };
    assert_eq!(v.status, "paused");
    assert_eq!(v.stages[1].state, "paused");
    assert_eq!(v.stages[2].returns, 0);
    sent.borrow_mut().clear();
    let ask = "```dendra-pass\n물음: 어느 글씨체\n```";
    let v = run(&c.s, no, false, &scripted(&[ask], &sent), &none).unwrap();
    assert_eq!(v.status, "paused");
    let v = run(&c.s, no, false, &scripted(&[&b, PASS], &sent), &none).unwrap();
    assert_eq!(v.status, "done", "{}", v.why);
    let sent = sent.borrow();
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[0].0, v.stages[1].node.unwrap());
    let first = &sent[0].1;
    assert!(first.contains("사람이 고쳐 달라고 했습니다"), "{first}");
    assert!(first.contains("글씨가 튀어."), "{first}");
    assert!(!first.contains("[Dendra: 알림]"), "{first}");
    assert!(first.contains("글씨는 sprites.mjs로 뽑습니다."), "{first}");
    assert!(sent[1].1.contains("이어서를 눌렀습니다"));
    assert_eq!(sent[2].0, looked);
    assert!(sent[2].1.contains("글씨가 튀어."), "{}", sent[2].1);
    let l = dendra_core::lang::Lang::Ko;
    assert_eq!(super::super::marks::phase(l, first, false), Some("고치기"));
}

#[test]
fn 카드_216_물은_것에_답하면_이을_수_있다() {
    let c = company("답하면 이어 가기");
    let sent = Sent::default();
    let none = |_: usize, _: i64| {};
    let (no, node) = paused_on_question(&c, &sent);
    let goes = || view(&c.s, &c.repo, no).goes;
    assert!(!goes(), "아직 답하지 않았다");
    after_person_turn(&c.s, node, ASK, false);
    assert!(!goes());
    after_person_turn(&c.s, node, "글을 고쳤습니다.", false);
    assert!(goes());
    run(&c.s, no, false, &scripted(&[ASK], &sent), &none).unwrap();
    assert!(!goes());
    refused(node);
    after_person_turn(&c.s, node, &made("그림 두 장"), false);
    assert!(!goes());
    after_person_turn(&c.s, node, &made("그림 두 장"), false);
    assert!(!goes());
}
