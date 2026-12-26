use super::done_mark;

#[test]
fn 끝의_한_줄로_적은_번호만_읽는다() {
    assert_eq!(
        done_mark("했습니다.\n<!-- done: 1,2 -->"),
        Some(Ok(vec![1, 2]))
    );
    assert_eq!(
        done_mark("<!-- done：2, 1, 2 -->\n<!-- result: 고침 -->\n"),
        Some(Ok(vec![2, 1]))
    );
    assert_eq!(
        done_mark("```\n코드\n```\n<!-- done: 1 -->"),
        Some(Ok(vec![1])),
        "닫힌 울타리 뒤"
    );
    assert!(matches!(done_mark("<!-- done: 전부 -->"), Some(Err(_))));
    assert!(matches!(done_mark("<!-- done: -->"), Some(Err(_))));
    assert!(matches!(done_mark("<!-- done: 0 -->"), Some(Err(_))));
    for no in [
        "```\n<!-- done: 1 -->",
        "````\n```\n<!-- done: 1 -->\n```\n````",
        "> <!-- done: 1 -->",
        "- <!-- done: 1 -->",
        "\t<!-- done: 1 -->",
        "앞 <!-- done: 1 -->",
        "<!-- done: 1 --> 뒤",
        "<!-- done: 1 --> <!-- x -->",
        "<!-- undone: 1 -->",
        "<!-- done: 1 -->\n가\n나\n다",
    ] {
        assert_eq!(done_mark(no), None, "{no}");
    }
}
