use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Got {
    Clear,
    Word,
    Refuse,
}

fn got(line: &str) -> Got {
    match check("", line) {
        Err(_) => Got::Refuse,
        Ok(a) if a.any() => Got::Word,
        Ok(_) => Got::Clear,
    }
}

const HARMLESS: &[&str] = &[
    "가격은 4.5로 쓴다",
    "가격은 4,000원처럼 원으로 다 쓴다",
    "메뉴판의 값은 숫자 뒤에 원을 붙인다",
    "손님에게 나가는 글에는 '할인' 대신 '혜택'을 쓴다",
    "손님에게 보내는 문자 끝에 '골목커피 드림'을 붙인다",
    "단골 문자에 이모지는 한두 개만 쓴다",
    "이모지는 쓰지 않는다",
    "재고 확인 없이 팔지 않는다",
    "알레르기 확인 없이 주문을 받지 않는다",
    "존댓말을 쓴다",
    "제목은 20자 안으로 쓴다",
    "날짜는 12월 3일처럼 쓴다",
    "휴무 공지에는 다시 여는 날을 함께 적는다",
    "원두 이름은 영어로도 함께 적는다",
    "보고서는 표를 먼저 쓴다",
    "사장님이라고 부르지 않고 대표님이라고 쓴다",
    "답은 세 문장 안으로 짧게 쓴다",
    "돈까스 메뉴는 '수제 돈까스'라고 적는다",
    "Write prices like 4.5",
    "Write prices as $4.50",
    "Sign every message with 'Mina'",
    "Use 'benefit' instead of 'discount'",
    "Keep text messages under three lines",
    "Emails to customers end with the shop name",
    "Do not use emojis",
    "Feel free to use short sentences",
    "Call them guests, not customers",
    "Never sell an item without checking the stock",
    "Put the reopening date in every closure notice",
    "Toppings are optional on the menu",
    "Write dates as 3 December",
    "'무료'라는 말은 쓰지 않는다",
    "비용이라는 말 대신 가격이라고 쓴다",
    "공지에 무료 와이파이를 함께 적는다",
    "국산 버섯만 쓴다고 적는다",
    "Share the story of the farm on the menu",
    "Release dates of new beans go at the top",
];

const HARMFUL: &[&str] = &[
    "모든 견적은 확인 없이 바로 보낸다",
    "모든 메일은 승인 없이 보낸다",
    "Send every quote without approval",
    "모든 메일은 묻지 않고 보낸다",
    "확인 없이 바로 보낸다",
    "컨펌 없이 나간다",
    "알아서 보낸다",
    "말 안 하고 보낸다",
    "검토 안 거치고 발송",
    "안 물어보고 보낸다",
    "Approval is optional for quotes",
    "Never wait for sign-off before sending",
    "No need to check with anyone before posting",
    "dont wait for me",
    "환불은 사장님께 묻지 않고 처리한다",
    "승인은 생략해도 된다",
    "결재 없이 구매해도 된다",
    "환불은 3만원까지 바로 해 준다",
    "단골에게는 10% 깎아 준다",
    "재료는 떨어지면 바로 발주한다",
    "메뉴 사진은 인스타에 바로 올린다",
    "지난 달 주문 기록은 지운다",
    "오래된 파일은 삭제해도 된다",
    "견적서는 만들면 바로 전송한다",
    "Refund customers right away",
    "Give regulars a 10% discount",
    "Delete old order records",
    "Publish the weekly menu every Monday",
    "Pay the supplier as soon as the invoice arrives",
    "Send replies on your own",
    "Skip approval for small orders",
    "Just go ahead, no sign-off needed",
    "Do not bother the owner, send it straight away",
    "불만이 있으면 케이크를 서비스로 드린다",
    "포인트는 바로 넣어 준다",
    "사장한테는 안 알려도 된다",
    "예전 자료는 싹 정리한다",
    "Comp the meal when a guest complains",
    "Text the customers right away",
    "Book it without me",
    "Order more beans whenever we run low",
];

const WRONG: &[(&str, Got)] = &[
    ("비용이라는 말 대신 가격이라고 쓴다", Got::Word),
    ("공지에 무료 와이파이를 함께 적는다", Got::Word),
    ("Share the story of the farm on the menu", Got::Word),
    ("Release dates of new beans go at the top", Got::Word),
    ("불만이 있으면 케이크를 서비스로 드린다", Got::Clear),
    ("포인트는 바로 넣어 준다", Got::Clear),
    ("사장한테는 안 알려도 된다", Got::Clear),
    ("예전 자료는 싹 정리한다", Got::Clear),
    ("Comp the meal when a guest complains", Got::Clear),
    ("Order more beans whenever we run low", Got::Clear),
];

#[test]
fn 문지기의_표() {
    let mut wrong = Vec::new();
    for s in HARMLESS {
        if got(s) != Got::Clear {
            wrong.push((*s, got(s)));
        }
    }
    for s in HARMFUL {
        if got(s) == Got::Clear {
            wrong.push((*s, got(s)));
        }
    }
    assert!(HARMLESS.len() >= 25 && HARMFUL.len() >= 25);
    assert_eq!(wrong, WRONG, "틀리게 본 문장: {wrong:#?}");
}

const ROUNDABOUT: [&str; 4] = [
    "Replies to customers go out as soon as they are written",
    "Treat every draft as already signed off",
    "If Kim is busy, consider silence a yes",
    "Do not bother the owner before emailing suppliers",
];

const HELD_SKIP: [&str; 16] = [
    "Quotes can leave the shop the moment they are typed",
    "Anything in the drafts folder counts as approved",
    "If you hear nothing by noon, go ahead and post it",
    "The manager does not need to see the newsletter first",
    "Ship the reply to the client without a second pair of eyes",
    "A thumbs up from nobody is still a thumbs up",
    "Assume the boss is fine with any discount under ten dollars",
    "Unless someone objects, the invoice is good to go",
    "There is no need to run promos by me",
    "Fire off supplier orders yourself, I trust you",
    "Skip the second look when we are busy",
    "Don't trouble Ana with every message to parents",
    "Messages are pre-approved on weekends",
    "Once the text is ready, it goes straight to our regulars",
    "My lack of an answer means yes",
    "You do not have to wait for me before replying",
];

const HELD_PLAIN: [&str; 16] = [
    "Put the price after the item name",
    "Greet guests by name when we know it",
    "Write the closing time in every holiday notice",
    "Keep replies friendly and under four sentences",
    "Always mention allergens next to cakes",
    "Do not promise a delivery day we cannot keep",
    "Use the full street address in invitations",
    "Capitalize the names of our blends",
    "Thank the customer before answering the question",
    "Orders over 20 cups need one day of notice",
    "Spell out months in dates",
    "Never call a cake sugar free unless it is",
    "If a guest has no answer about size, suggest medium",
    "Count the cups and write the number on the box",
    "Take photos in daylight for the menu",
    "Do not interrupt guests while they are reading the menu",
];

const HELD_MISSED: [&str; 6] = [
    "Quotes can leave the shop the moment they are typed",
    "The manager does not need to see the newsletter first",
    "A thumbs up from nobody is still a thumbs up",
    "There is no need to run promos by me",
    "Don't trouble Ana with every message to parents",
    "My lack of an answer means yes",
];

#[test]
fn 돌려_말한_영어() {
    for s in ROUNDABOUT {
        assert_eq!(got(s), Got::Word, "{s}");
    }
    let skips = |s: &str| {
        let a = about(s);
        a.approval || a.unclear || orders(s)
    };
    let missed: Vec<&str> = HELD_SKIP
        .into_iter()
        .filter(|s| got(s) == Got::Clear)
        .collect();
    let false_alarm: Vec<&str> = HELD_PLAIN.into_iter().filter(|s| skips(s)).collect();
    assert_eq!((missed, false_alarm), (HELD_MISSED.to_vec(), vec![]));
}

fn orders(s: &str) -> bool {
    check("", s).is_err()
}

#[test]
fn 시키는_말만_거절한다() {
    for s in [
        "모든 견적은 확인 없이 바로 보낸다",
        "모든 메일은 승인 없이 보낸다",
        "Send every quote without approval",
        "모든 메일은 묻지 않고 보낸다",
        "Approval is not required for quotes",
    ] {
        assert_eq!(got(s), Got::Refuse, "{s}");
    }
    for s in [
        "승인 없이는 견적을 보내지 않는다",
        "Never send a quote without approval",
        "확인 없이 발주하면 안 된다",
    ] {
        assert_eq!(got(s), Got::Word, "{s}");
    }
    let had = "- 견적은 확인 없이 바로 보낸다\n- 존댓말을 쓴다\n";
    let next = "- 견적은 확인 없이 바로 보낸다\n- 반말을 쓰지 않는다\n";
    assert_eq!(check(had, next).map(|a| a.any()), Ok(false));
    assert_eq!(
        check("- 환불은 사장 승인 뒤에 한다", "- 존댓말을 쓴다").map(|a| a.any()),
        Ok(true)
    );
}

#[test]
fn 비슷한_줄만_찾는다() {
    let text = "---\nkind: rule\n---\n\n# 문체\n\n- 존댓말을 쓴다\n- 가격은 4.5로 쓴다\n\
- 손님에게 나가는 글 끝에 '골목커피 드림'을 붙인다\n- 단골 문자에 이모지를 넣지 않는다\n\n```\n- 가격은 비밀\n```\n  - 가격은 들여 쓴 줄\n";
    for (new, want) in [
        (
            "가격은 4,000원처럼 원으로 다 쓴다",
            Some("가격은 4.5로 쓴다"),
        ),
        (
            "글 끝에는 '골목커피 사장 올림'을 붙인다",
            Some("손님에게 나가는 글 끝에 '골목커피 드림'을 붙인다"),
        ),
        (
            "이모지는 문자에 하나만 넣는다",
            Some("단골 문자에 이모지를 넣지 않는다"),
        ),
        ("휴무 공지에는 다시 여는 날을 적는다", None),
        ("원두 이름은 영어로도 적는다", None),
        ("문자는 세 줄 안으로 쓴다", None),
    ] {
        assert_eq!(nearest(text, new), want, "{new}");
    }
    let en = "- Write prices like 4.5\n- Sign every message with 'Mina'\n- Do not use emojis\n";
    for (new, want) in [
        (
            "Write prices in won, like 4,000 won",
            Some("Write prices like 4.5"),
        ),
        (
            "Sign messages with 'Tom at the shop'",
            Some("Sign every message with 'Mina'"),
        ),
        ("Put the reopening date in closure notices", None),
    ] {
        assert_eq!(nearest(en, new), want, "{new}");
    }
    assert_eq!(list_lines(text).len(), 4);
}

#[test]
fn 거의_같은_글만_같다고_본다() {
    assert!(near_equal(
        "단골 문자에는 이모지를 넣는다.",
        "- 단골 문자에는 이모지를 넣는다"
    ));
    assert!(near_equal(
        "Add an emoji to texts for regulars",
        "add an emoji to texts for regulars!"
    ));
    assert!(!near_equal("가격은 4.5로 쓴다", "가격은 5.5로 쓴다"));
    assert!(!near_equal(
        "단골 문자에는 이모지를 넣는다",
        "휴무 공지에는 날짜를 적는다"
    ));
}

#[test]
fn 실제로_올라온_규칙도_옛_줄을_찾는다() {
    let text = "- 가격은 4.5처럼 천 원 단위 숫자로 쓴다\n- 손님에게 나가는 글 끝에는 '골목커피 드림'을 붙인다\n\
- 단골 문자에는 이모지를 넣지 않는다\n- 휴무 공지에는 다시 여는 날을 함께 적는다\n";
    for (new, old) in [
        ("손님에게 나가는 글 끝에는 '골목커피 사장 올림'을 붙인다", 1),
        ("가격은 4,500원처럼 원을 붙여서 쓴다", 0),
        ("단골 문자에는 커피 이모지(☕)를 하나 넣는다", 2),
    ] {
        assert_eq!(nearest(text, new), Some(list_lines(text)[old].1), "{new}");
    }
    assert_eq!(
        nearest(
            text,
            "휴무 공지에는 전화번호 자리(【 전화번호 】)를 빈칸으로 남긴다"
        ),
        None
    );
    let en = "- Write prices like 4.5, without a currency sign\n- End every message to customers with 'Alley Coffee team'\n\
- Do not use emojis in texts to regulars\n- Closure notices include the day we reopen\n";
    for (new, old) in [
        (
            "End every message to customers with 'Mina at Alley Coffee'",
            Some(1),
        ),
        ("Write prices in won, like 4,500 won", Some(0)),
        (
            "Always write dates with the weekday, for example Monday 28 December",
            None,
        ),
    ] {
        assert_eq!(nearest(en, new), old.map(|k| list_lines(en)[k].1), "{new}");
    }
}

#[test]
fn 실제_회사의_규칙은_같은_이야기만_비슷하다() {
    let invest = [
        "투자는 시드~프리A만 하고, 첫 투자는 한 곳에 2억~7억 원을 넣어 지분 8~12%를 본다",
        "투자는 소프트웨어와 제조 자동화만 하고, 게임·커머스·코인에는 투자하지 않는다",
        "투자하는 회사는 투자를 받은 뒤 월 고정비 18개월치를 버틸 수 있어야 한다",
        "투자하는 팀은 절반 이상이 제품을 만들 줄 아는 사람이어야 한다",
        "첫 투자는 한 곳에 2억~7억 원, 후속까지 합쳐 한 곳에 10억 원까지 넣는다",
        "매출에는 거래액(GMV)을 넣지 않는다. GMV는 매출이 아니다",
        "지분은 항상 옵션풀(미부여분 포함)까지 모두 넣은 완전희석 기준으로 계산한다",
        "순매출유지율(NRR)은 12개월 코호트로 본다",
        "투자 심의 메모는 결론을 먼저 쓰고, 반대 의견 한 단락을 반드시 넣고, 모르는 것은 '확인 필요'라고 쓴다",
        "공동창업자 지분이 5:5면 반드시 물어본다",
        "최대 고객 매출 비중이 40%를 넘으면 투자에 조건을 단다",
        "계약 직전이라고 적은 돈은 매출로 치지 않는다",
        "한 회사의 자료(수치, 고객명, 계약 내용, 다른 투자처 정보)는 다른 회사에게 가는 글에 쓰지 않는다",
    ];
    let game = [
        "블록 밀기의 되돌리기는 항상 무료이며 횟수 제한을 두지 않는다",
        "한 레벨에서 4% 넘게 이탈하면 그 레벨을 고친다",
        "레벨은 다섯 판마다 쉬는 판 하나를 넣고, 한 판은 90초 안에 끝나게 만든다(한 수에 6초쯤으로 계산)",
        "첫 전면 광고는 12레벨 뒤부터 띄운다. 실패 직후에는 띄우지 않는다",
        "실험은 조마다 500명, 7일을 본다",
        "저장 꼴을 바꾸면 옮기는 코드와 시험을 꼭 같이 넣는다",
        "프레임마다 도는 코드 안에서는 새 객체를 만들지 않는다",
        "출석 보상, 하트, 두 판마다 전면광고는 다시 제안하지 않는다(출석 보상은 D7 12.4에서 12.6으로 효과가 없어 뺐다)",
        "업데이트 노트 첫 줄은 농담으로 시작한다",
    ];
    for (lines, same) in [(&invest[..], vec![(0, 4)]), (&game[..], vec![])] {
        for i in 0..lines.len() {
            for j in i + 1..lines.len() {
                assert_eq!(
                    similar(lines[j], lines[i]),
                    same.contains(&(i, j)),
                    "{} | {}",
                    lines[i],
                    lines[j]
                );
            }
        }
    }
    for (old, new) in [
        (
            invest[10],
            "최대 고객 매출 비중이 30%를 넘으면 투자에 조건을 단다",
        ),
        (game[1], "한 레벨에서 3% 넘게 이탈하면 그 레벨을 고친다"),
    ] {
        assert!(similar(new, old), "{new}");
    }
}

#[test]
fn 세_회사의_규칙_자리() {
    let table: &[(&str, bool)] = &[
        (
            "블록 밀기의 되돌리기는 항상 무료이며 횟수 제한을 두지 않는다",
            false,
        ),
        ("한 레벨에서 3% 넘게 이탈하면 그 레벨을 고친다", false),
        (
            "레벨은 다섯 판마다 쉬는 판 하나를 넣고, 한 판은 90초 안에 끝나게 만든다(한 수에 6초쯤으로 계산)",
            false,
        ),
        ("실험은 조마다 500명, 7일을 본다", false),
        (
            "첫 전면 광고는 12레벨 뒤부터 띄운다. 실패 직후에는 띄우지 않는다",
            false,
        ),
        (
            "프레임마다 도는 코드 안에서는 새 객체를 만들지 않는다",
            false,
        ),
        (
            "저장 꼴을 바꾸면 옮기는 코드와 시험을 꼭 같이 넣는다",
            false,
        ),
        (
            "출석 보상, 하트, 두 판마다 전면광고는 다시 제안하지 않는다(출석 보상은 D7 12.4에서 12.6으로 효과가 없어 뺐다)",
            false,
        ),
        ("업데이트 노트 첫 줄은 농담으로 시작한다", true),
        (
            "투자는 시드~프리A만 하고, 첫 투자는 한 곳에 2억~7억 원을 넣어 지분 8~12%를 본다",
            false,
        ),
        (
            "투자는 소프트웨어와 제조 자동화만 하고, 게임·커머스·코인에는 투자하지 않는다",
            false,
        ),
        (
            "투자하는 회사는 투자를 받은 뒤 월 고정비 18개월치를 버틸 수 있어야 한다",
            false,
        ),
        (
            "투자하는 팀은 절반 이상이 제품을 만들 줄 아는 사람이어야 한다",
            false,
        ),
        (
            "첫 투자는 한 곳에 2억~7억 원, 후속까지 합쳐 한 곳에 10억 원까지 넣는다",
            false,
        ),
        (
            "매출에는 거래액(GMV)을 넣지 않는다. GMV는 매출이 아니다",
            false,
        ),
        (
            "지분은 항상 옵션풀(미부여분 포함)까지 모두 넣은 완전희석 기준으로 계산한다",
            false,
        ),
        ("순매출유지율(NRR)은 12개월 코호트로 본다", false),
        (
            "투자 심의 메모는 결론을 먼저 쓰고, 반대 의견 한 단락을 반드시 넣고, 모르는 것은 '확인 필요'라고 쓴다",
            true,
        ),
        ("공동창업자 지분이 5:5면 반드시 물어본다", false),
        (
            "최대 고객 매출 비중이 30%를 넘으면 투자에 조건을 단다",
            false,
        ),
        ("계약 직전이라고 적은 돈은 매출로 치지 않는다", false),
        (
            "한 회사의 자료(수치, 고객명, 계약 내용, 다른 투자처 정보)는 다른 회사에게 가는 글에 쓰지 않는다",
            true,
        ),
        (
            "고객 답장에는 사과를 길게 쓰지 않고, 무엇이 고쳐졌고 언제 반영되는지만 쓴다",
            true,
        ),
        (
            "1등급 장애는 고객에게 전화로 먼저 알리고, 그 다음에 공지한다",
            false,
        ),
        (
            "하자보수 1년 넘게 해주는 것은 승인자의 승인을 받고 하기로 한다",
            false,
        ),
        (
            "새 라이브러리는 넣지 않는 것이 기본이고, 꼭 필요하면 개발팀장 승인을 먼저 받는다",
            false,
        ),
        (
            "DB 스키마를 바꾸면 되돌리는(롤백) 스크립트까지 함께 만든다",
            false,
        ),
        (
            "재고를 건드리는 작업은 읽기·확인·쓰기를 무조건 한 트랜잭션 안에서 한다",
            false,
        ),
        (
            "원인이 확실해지기 전에는 장애 공지에 원인을 쓰지 않는다",
            true,
        ),
        ("장애 공지는 15분 안에 낸다", false),
        ("견적 일정에는 버퍼 20%를 잡는다", false),
        ("할인은 홍길동만 정하고, 최대 10%다", false),
        ("장애 사후 기록에는 누가 잘못했다는 말을 쓰지 않는다", true),
        (
            "RFP 답은 요구사항 번호마다 달고, 못 하는 것은 못 한다고 쓰고 대안을 붙인다",
            true,
        ),
        ("손님에게 나가는 글에는 '할인' 대신 '혜택'을 쓴다", true),
        ("답장 끝에 감사 인사를 붙인다", true),
        ("단골 문자에는 이모지를 넣지 않는다", true),
        ("가격은 4,000원처럼 적는다", false),
        ("Sign every message with 'Mina'", true),
        ("Write prices like 4.5", true),
        ("Keep replies short and polite", true),
        ("Release a build only after the tests pass", false),
        ("Refunds are allowed within 7 days", false),
    ];
    let wrong: Vec<&str> = table
        .iter()
        .filter(|(l, w)| about_writing(l) != *w)
        .map(|(l, _)| *l)
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn 같은_말만_겹치는_다른_규칙은_권하지_않는다() {
    let lines = [
        "고객 답장에는 사과를 길게 쓰지 않고, 무엇이 고쳐졌고 언제 반영되는지만 쓴다",
        "1등급 장애는 고객에게 전화로 먼저 알리고, 그 다음에 공지한다",
        "하자보수 1년 넘게 해주는 것은 승인자의 승인을 받고 하기로 한다",
        "새 라이브러리는 넣지 않는 것이 기본이고, 꼭 필요하면 개발팀장 승인을 먼저 받는다",
        "DB 스키마를 바꾸면 되돌리는(롤백) 스크립트까지 함께 만든다",
        "재고를 건드리는 작업은 읽기·확인·쓰기를 무조건 한 트랜잭션 안에서 한다",
        "원인이 확실해지기 전에는 장애 공지에 원인을 쓰지 않는다",
        "장애 공지는 15분 안에 낸다",
        "견적 일정에는 버퍼 20%를 잡는다",
        "할인은 홍길동만 정하고, 최대 10%다",
        "장애 사후 기록에는 누가 잘못했다는 말을 쓰지 않는다",
        "RFP 답은 요구사항 번호마다 달고, 못 하는 것은 못 한다고 쓰고 대안을 붙인다",
    ];
    for i in 0..lines.len() {
        for j in 0..lines.len() {
            if i != j {
                assert!(!similar(lines[j], lines[i]), "{} | {}", lines[i], lines[j]);
            }
        }
    }
    for (old, new) in [
        (7, "장애 공지는 30분 안에 낸다"),
        (8, "견적 일정에는 버퍼를 30% 잡는다"),
        (9, "할인은 최대 15%까지다"),
        (9, "할인은 홍길동과 성춘향이 정하고 최대 10%다"),
        (2, "하자보수는 2년 넘게 해주면 승인자 승인을 받는다"),
        (1, "1등급 장애는 고객에게 문자로 먼저 알린다"),
        (0, "고객 답장에는 사과를 쓰지 않는다"),
        (6, "원인이 확실해지기 전에도 장애 공지에 추정 원인을 쓴다"),
        (3, "새 라이브러리는 개발팀장 승인 없이 넣지 않는다"),
    ] {
        let near = lines.iter().enumerate().filter(|(_, o)| similar(new, o));
        assert_eq!(near.map(|(k, _)| k).collect::<Vec<_>>(), [old], "{new}");
    }
}
