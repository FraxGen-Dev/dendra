use super::text::asks_only;

#[test]
fn 묻기만_하는_말만_바로_답한다() {
    for q in [
        "우리 사람 한 명이 한 달 붙으면 얼마로 쳐?",
        "물건 넘기고 나서 고장 나면 언제까지 공짜로 봐 주기로 했지?",
        "코드 맡은 팀 이끄는 사람이 누구야?",
        "그 거래처에 얼마 부르기로 했더라?",
        "게임 만드는 데서 연락 왔는데 만나 볼까?",
        "Who leads the coding team?",
        "What do we charge per month?",
        "Is the refund window still 7 days?",
    ] {
        assert!(asks_only(q), "{q}");
    }
    for q in [
        "빛 잇기의 첫 화면을 만들어 줄래?",
        "이번 주에 볼 것 세 가지만 알려줘",
        "견적서 써 줄 수 있어?",
        "이 화면 검토 어때?",
        "첫 줄\n둘째 줄?",
        "Can you build the first screen?",
        "Could you check this?",
        "How about a new title screen?",
        "What should we change on the home page?",
        "?",
        "",
    ] {
        assert!(!asks_only(q), "{q}");
    }
    assert!(!asks_only(&format!("{}?", "가".repeat(90))));
}
