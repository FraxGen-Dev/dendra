use super::*;

const KB: [&str; 8] = [
    "환불 기한: 결제하고 14일 안에 돌려준다",
    "서버 점검: 매주 수요일 새벽 4시",
    "월급날: 매달 25일, 휴일이면 앞당겨 준다",
    "주차 등록: 차 번호를 총무에게 알린다",
    "휴가 신청: 사흘 전까지 팀장에게",
    "Delivery truck: book two days before the move",
    "Refund policy: deposit returned within 7 days",
    "원자재 발주: 알루미늄 판은 2주 전에 주문",
];

fn all(_: usize) -> bool {
    true
}

fn said(q: &str) -> Vec<(String, f32)> {
    words(q).into_iter().map(|w| (w, 1.0)).collect()
}

fn near(m: &Meaning, q: &str) -> Vec<usize> {
    let q = said(q);
    let phrase = q.iter().map(|(w, n)| (w.as_str(), *n));
    m.rank(std::iter::once(phrase), &all)
}

#[test]
fn 담은_표가_열리고_조각_이름이_정렬돼_있다() {
    let t = tables();
    assert_eq!(t.len(), TABLES.len());
    for names in [t[0].known, t[0].bare] {
        let n = names.offsets.len() / 4 - 1;
        let name = |i| {
            let at = |i| u32_at(names.offsets, i).unwrap();
            &names.text[at(i)..at(i + 1)]
        };
        assert!(n > 10_000 && (1..n).all(|i| name(i - 1) < name(i)));
        for i in [0, 1, n / 2, n - 1] {
            assert_eq!(names.find(name(i)), Some(i));
        }
        assert_eq!(names.find(b"\xff"), None);
    }
}

#[test]
fn 낱말은_조사를_떼고_악센트를_풀어_끊는다() {
    assert_eq!(
        words("서버에서는 점검을, 점검이! API를 위로 ABC-12"),
        ["서버", "점검", "api", "위로", "abc", "12"]
    );
    assert_eq!(
        decomposed("é환a\u{301}"),
        ['e', '\u{1112}', '\u{116a}', '\u{11ab}', 'a']
    );
}

#[test]
fn 연습_셈과_같은_등수가_나온다() {
    let m = Meaning::of(KB.into_iter());
    for (q, want) in [
        (
            "손님이 돈을 돌려 달라는데 언제까지 되나요",
            &[0, 2, 4, 6][..],
        ),
        ("급여는 언제 들어오죠", &[2, 1, 4, 6]),
        ("연차 쓰려면 누구한테 말해야 해", &[3, 2]),
        ("when can the client get their money back", &[6, 0, 2, 5]),
        ("자동차를 회사에 세우고 싶어", &[3, 4, 5]),
    ] {
        assert_eq!(near(&m, q), want, "{q}");
    }
    let q = said("급여는 언제 들어오죠");
    let phrase = q.iter().map(|(w, n)| (w.as_str(), *n));
    assert_eq!(m.rank(std::iter::once(phrase), &|i| i != 2), [1, 4, 6]);
}

#[test]
fn 아는_조각이_없으면_아무것도_더하지_않는다() {
    let m = Meaning::of(KB.into_iter());
    for q in ["", "   ", "!!! ??? …", "🎉🎉", "ꙮꙮ ሀሁ"] {
        assert!(near(&m, q).is_empty(), "{q:?}");
    }
    let none = Meaning::with(&[], KB.into_iter());
    assert!(near(&none, "환불").is_empty());
    assert!(near(&Meaning::default(), "환불").is_empty());
}

#[test]
fn 이상한_지식_글에도_죽지_않는다() {
    let long = "가".repeat(100_000);
    let many = "환불 refund ".repeat(20_000);
    let odd = [
        "",
        " \u{0}\u{1}\u{fffd}",
        &long,
        &many,
        "漢字abc한글ｱｲｳ\u{301}\u{301}",
        "İİİ ﬀ ǅ Å ㄱㄴ",
        "\u{ac00}\u{d7a3}",
    ];
    for texts in [&odd[..], &odd[..1], &odd[2..3], &[]] {
        let m = Meaning::of(texts.iter().copied());
        for q in odd.iter().chain(&["환불"]) {
            assert!(near(&m, q).iter().all(|i| *i < texts.len()));
        }
    }
    assert!(near(&Meaning::of(["환불 기한"].into_iter()), "환불").is_empty());
}

#[test]
fn 어긋난_표는_열지_않고_넘겨_읽지_않는다() {
    let good = TABLES[0];
    for cut in [0, 3, 4, 19, 20, 1000, good.len() / 2, good.len() - 1] {
        assert!(Table::open(&good[..cut]).is_none(), "{cut}");
    }
    let mut head = b"DNMT".to_vec();
    for n in [1u32, u32::MAX, u32::MAX, u32::MAX] {
        head.extend(n.to_le_bytes());
    }
    assert!(Table::open(&head).is_none());
    let names = Names {
        offsets: &[9, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0],
        text: b"a",
    };
    assert_eq!(names.find(b"a"), None);
}
