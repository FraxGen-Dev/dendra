use std::io::Cursor;
use std::time::{Duration, Instant};

use super::*;

fn spec() -> Spec {
    Spec::default()
}

fn go(data: &[u8], spec: &Spec) -> String {
    run(
        Cursor::new(data),
        data.len() as u64,
        spec,
        Limits::default(),
    )
    .unwrap()
}

fn lines(s: &str) -> Vec<&str> {
    s.lines().collect()
}

fn text(s: &str) -> Vec<String> {
    vec![s.into()]
}

const SALES: &str = "\u{feff}날짜,지점,품목,금액,수량\n\
2026-01-05,강남,\"김밥, 참치\",\"₩1,200\",2\n\
2026-01-31,홍대,라면,3000원,1\n\
2026-02-01,강남,라면,(500),1\n\
2026-02-02,강남,\"두 줄\n이름\",0.1,1\n\
2026-02-03,홍대,라면,0.2,\n\
2026-02-04,홍대,라면,없음,x\n\
\n\
짧은,줄\n";

#[test]
fn 거르고_묶어_정확히_더하고_뺀_것을_알린다() {
    let out = go(
        SALES.as_bytes(),
        &Spec {
            by: text("지점"),
            sum: text("금액"),
            count: true,
            ..spec()
        },
    );
    let l = lines(&out);
    assert_eq!(l[0], "자료 6줄(머리글 빼고), 조건에 맞는 줄 6");
    assert_eq!(l[1], "지점\t수\t합(금액)");
    assert_eq!(l[2], "강남\t3\t700.1");
    assert_eq!(l[3], "홍대\t3\t3000.2");
    assert!(out.contains("열 수가 머리글과 다른 줄 1개"), "{out}");
    assert!(out.contains("빈 줄 1개"), "{out}");
    assert!(out.contains("숫자가 아님 1"), "{out}");
}

#[test]
fn 조건과_달_묶음과_정렬() {
    let out = go(
        SALES.as_bytes(),
        &Spec {
            wheres: vec!["품목=라면".into(), "날짜>=2026-02-01".into()],
            by: text("날짜:month"),
            avg: text("금액"),
            min: text("날짜"),
            max: text("금액"),
            distinct: text("지점"),
            ..spec()
        },
    );
    let l = lines(&out);
    assert_eq!(
        l[1],
        "날짜:month\t평균(금액)\t최소(날짜)\t최대(금액)\t종류 수(지점)"
    );
    assert_eq!(l[2], "2026-02\t-249.9\t2026-02-01\t0.2\t2");
    let out = go(
        SALES.as_bytes(),
        &Spec {
            by: text("품목"),
            sum: text("금액"),
            sort: Some("금액".into()),
            top: Some(2),
            ..spec()
        },
    );
    let l = lines(&out);
    assert!(l[2].starts_with("라면\t2500.2"), "{out}");
    assert!(l[3].starts_with("김밥, 참치\t1200"), "{out}");
    assert!(out.contains("2개만 보임"), "{out}");
    let out = go(
        SALES.as_bytes(),
        &Spec {
            wheres: vec!["금액>100".into()],
            count: true,
            ..spec()
        },
    );
    assert!(out.contains("조건에 맞는 줄 2"), "{out}");
    assert!(out.contains("견줄 수 없는 칸이 있는 줄 1개"), "{out}");
    let out = go(
        SALES.as_bytes(),
        &Spec {
            wheres: vec!["품목~김밥".into()],
            ..spec()
        },
    );
    assert!(out.contains("김밥, 참치\t₩1,200"), "{out}");
}

#[test]
fn 열_보기와_tsv와_큰_합() {
    let out = go(SALES.as_bytes(), &spec());
    assert!(out.contains("- 금액: 5/0/1/0"), "{out}");
    assert!(out.contains("처음 줄:"), "{out}");
    let tsv = "a\tb\n1,000\t007\n2,000\t7\n";
    let out = go(
        tsv.as_bytes(),
        &Spec {
            wheres: vec!["b=007".into()],
            sum: text("a"),
            ..spec()
        },
    );
    assert!(out.contains("조건에 맞는 줄 1\n합(a)\n1000\n"), "{out}");
    let mut big = String::from("v\n");
    for _ in 0..100_000 {
        big.push_str("9007199254740993.01\n");
    }
    let out = go(
        big.as_bytes(),
        &Spec {
            sum: text("v"),
            ..spec()
        },
    );
    assert!(out.contains("900719925474099301000.00"), "{out}");
}

#[test]
fn 숫자_읽기() {
    let n = |s: &str| number(s).map(|(n, _)| show(n));
    assert_eq!(n("1,234,567").as_deref(), Some("1234567"));
    assert_eq!(n("-₩5.50").as_deref(), Some("-5.50"));
    assert_eq!(n("₩ -5").as_deref(), Some("-5"));
    assert_eq!(n("(1,000)").as_deref(), Some("-1000"));
    assert_eq!(n("12.5%").as_deref(), Some("12.5"));
    assert_eq!(n(".5").as_deref(), Some("0.5"));
    for bad in [
        "",
        "1,2",
        "12,34,567",
        "1e3",
        "-(3)",
        "(-3)",
        "abc",
        "1.2.3",
        "--1",
        ".",
    ] {
        assert_eq!(n(bad), None, "{bad}");
    }
}

#[cfg(windows)]
#[test]
fn cp949_파일() {
    let data = b"\xc1\xf6\xc1\xa1,\xb1\xdd\xbe\xd7\n\xb0\xad\xb3\xb2,1\n";
    let out = go(
        data,
        &Spec {
            by: text("지점"),
            sum: text("금액"),
            ..spec()
        },
    );
    assert!(out.contains("CP949"), "{out}");
    assert!(out.contains("강남\t1"), "{out}");
}

#[test]
fn 한도와_잘못된_파일은_멈추고_알린다() {
    let fail = |data: &[u8], s: &Spec, limits: Limits| {
        run(Cursor::new(data), data.len() as u64, s, limits).unwrap_err()
    };
    let d = Limits::default();
    assert!(fail(b"", &spec(), d).contains("빈 파일"));
    assert!(fail(b"a\n\x00\n", &spec(), d).contains("글자 파일"));
    assert!(fail(b"\xff\xfea\x00", &spec(), d).contains("UTF-16"));
    assert!(fail(b"a\n\"x\n", &spec(), d).contains("따옴표"));
    assert!(
        fail(
            "가\n".as_bytes(),
            &Spec {
                sum: text("없음"),
                ..spec()
            },
            d
        )
        .contains("있는 열: 가")
    );
    assert!(
        fail(
            b"a\n1\n",
            &Spec {
                wheres: text("a"),
                ..spec()
            },
            d
        )
        .contains("--where")
    );
    assert!(fail(b"a\n1\n", &spec(), Limits { file: 1, ..d }).contains("너무 커서"));
    assert!(fail(b"a\nxxxxxxxxxx\n", &spec(), Limits { row: 4, ..d }).contains("1MB"));
    let by = Spec {
        by: text("a"),
        ..spec()
    };
    assert!(fail(b"a\n1\n2\n3\n", &by, Limits { groups: 2, ..d }).contains("묶음이 2개"));
    let slow = Limits {
        time: std::time::Duration::ZERO,
        ..d
    };
    std::thread::sleep(std::time::Duration::from_millis(1));
    assert!(fail(b"a\n1\n", &spec(), slow).contains("시간 한도"));
}

#[test]
fn 들고_있는_글이_한도를_넘으면_멈춘다() {
    let long = "가".repeat(1000);
    let data: String = std::iter::once("이름,값\n".to_string())
        .chain((0..50).map(|i| format!("{long}{i},1\n")))
        .collect();
    let limits = Limits {
        held: 20_000,
        ..Limits::default()
    };
    let small = |s: &Spec| run(Cursor::new(data.as_bytes()), data.len() as u64, s, limits);
    for s in [
        Spec {
            by: text("이름"),
            count: true,
            ..spec()
        },
        Spec {
            distinct: text("이름"),
            ..spec()
        },
        Spec {
            wheres: text("값=1"),
            ..spec()
        },
    ] {
        assert!(small(&s).unwrap_err().contains("넘어 멈췄습니다"), "{s:?}");
    }
    assert!(
        small(&Spec {
            sum: text("값"),
            max: text("이름"),
            ..spec()
        })
        .is_ok()
    );
    assert!(
        small(&Spec {
            wheres: text("값=1"),
            top: Some(3),
            ..spec()
        })
        .is_ok()
    );
    let many = Spec {
        by: vec!["이름".into(); 41],
        ..spec()
    };
    assert!(small(&many).unwrap_err().contains("너무 많습니다"));
}

fn join_with(
    first: &[&[u8]],
    second: &[u8],
    spec: &Spec,
    limits: Limits,
) -> Result<String, String> {
    let source = |d: &[u8]| Source {
        input: Cursor::new(d.to_vec()),
        size: d.len() as u64,
    };
    run_files(
        first.iter().map(|d| source(d)).collect(),
        Some(source(second)),
        spec,
        limits,
    )
}

fn joined(first: &str, second: &str, spec: &Spec) -> String {
    join_with(
        &[first.as_bytes()],
        second.as_bytes(),
        spec,
        Limits::default(),
    )
    .unwrap()
}

const VISITS: &str = "date,user\n\
2026-01-01,a\n\
2026-01-01,b\n\
2026-01-02,a\n\
2026-01-02,a\n\
2026-01-08,b\n\
2026-01-03, c \n\
2026-01-03,\n\
2026-01-03,zz\n";

const USERS: &str = "user,install_date\n\
a,2026-01-01\n\
b,2026-01-01\n\
c,2026-01-03\n\
,2026-01-03\n";

fn retention() -> Spec {
    Spec {
        join: Some("users.csv".into()),
        on: text("user"),
        days: text("age=date-install_date"),
        by: text("install_date"),
        percent: vec![
            "D1=distinct(user,age=1)/distinct(user)".into(),
            "D7=distinct(user,age=7)/distinct(user)".into(),
        ],
        ..spec()
    }
}

#[test]
fn 두_표를_이어_날_수와_비율을_낸다() {
    let out = joined(VISITS, USERS, &retention());
    let l = lines(&out);
    assert_eq!(l[0], "자료 8줄(머리글 빼고), 이은 줄 6, 조건에 맞는 줄 6");
    assert!(
        l[1].contains("짝이 없는 줄 2, 여러 줄과 맞은 줄 0"),
        "{out}"
    );
    assert!(l[2].contains("열쇠가 빈 줄 1"), "{out}");
    assert!(l[3].contains("2026-01-08까지"), "{out}");
    assert_eq!(l[4], "install_date\tD1\tD7");
    assert_eq!(l[5], "2026-01-01\t50.00%\t50.00%");
    assert_eq!(l[6], "2026-01-03\t0.00%\t0.00%");
}

#[test]
fn 열_이름이_달라도_잇고_겹치는_이름은_번호로_가린다() {
    let orders = "\u{feff}주문,고객,지점,금액\n1,\"김, 철수\",강남,100\n2, 이영희 ,홍대,200\n3,없는 사람,홍대,5\n";
    let people = "이름,지점\n\"김, 철수\",부산\n이영희,대구\n이영희,광주\n";
    let spec = Spec {
        join: Some("p.csv".into()),
        on: text("고객=이름"),
        by: text("2.지점"),
        sum: text("금액"),
        ..spec()
    };
    let out = joined(orders, people, &spec);
    assert!(out.contains("여러 줄과 맞은 줄 1"), "{out}");
    assert!(out.contains("커질 수 있습니다"), "{out}");
    assert!(
        out.contains("2.지점\t합(금액)\n광주\t200\n대구\t200\n부산\t100\n"),
        "{out}"
    );
    let e = join_with(
        &[orders.as_bytes()],
        people.as_bytes(),
        &Spec {
            by: text("지점"),
            ..spec.clone()
        },
        Limits::default(),
    )
    .unwrap_err();
    assert!(e.contains("1.지점") && e.contains("2.지점"), "{e}");
    let out = joined(
        orders,
        people,
        &Spec {
            keep_unmatched: true,
            by: text("1.지점"),
            sum: text("금액"),
            count: true,
            ..spec.clone()
        },
    );
    assert!(out.contains("강남\t1\t100\n홍대\t3\t405\n"), "{out}");
    let out = joined(
        orders,
        people,
        &Spec {
            join: Some("p.csv".into()),
            on: text("고객=이름"),
            ..Spec::default()
        },
    );
    assert!(
        out.contains("주문\t고객\t1.지점\t금액\t이름\t2.지점"),
        "{out}"
    );
}

#[test]
fn 열쇠가_여럿이면_모두_같아야_하고_빈_열쇠는_맞지_않는다() {
    let a = "회사,월,매출\n가,1,10\n가,2,20\n,1,99\n";
    let b = "company,month,지분\n가,1,0.5\n,1,0.9\n";
    let out = joined(
        a,
        b,
        &Spec {
            join: Some("b".into()),
            on: vec!["회사=company".into(), "월=month".into()],
            sum: vec!["매출".into(), "지분".into()],
            ..spec()
        },
    );
    assert!(out.contains("이은 줄 1"), "{out}");
    assert!(out.contains("합(매출)\t합(지분)\n10\t0.5\n"), "{out}");
}

#[test]
fn 열이_같은_파일_여럿은_이어서_센다() {
    let a = "date,user\n2026-01-01,a\n";
    let b = "date,user\n2026-01-02,a\n";
    let run_them = |second: &str| {
        join_with(
            &[a.as_bytes(), second.as_bytes()],
            USERS.as_bytes(),
            &retention(),
            Limits::default(),
        )
    };
    assert!(run_them(b).unwrap().contains("2026-01-01\t100.00%\t0.00%"));
    assert!(run_them("day,user\n").unwrap_err().contains("머리글"));
}

#[test]
fn 날짜_꼴과_읽지_못한_날짜() {
    let data = "시작,끝\n\
2024-02-28,2024/03/01\n\
20240301,2024.02.28 23:59\n\
2026-12-31T23:00,20270101\n\
2026-02-29,2026-03-01\n\
01/02/2026,2026-03-01\n\
,2026-03-01\n\
2026-13-01,2026-03-01\n";
    let out = go(
        data.as_bytes(),
        &Spec {
            days: text("걸린날=끝-시작"),
            by: text("걸린날"),
            ..spec()
        },
    );
    assert!(
        out.contains("걸린날\t수\n\t4\n-2\t1\n1\t1\n2\t1\n"),
        "{out}"
    );
    assert!(out.contains("날 수를 내지 못한 줄 4개"), "{out}");
    assert!(
        out.contains("걸린날의 나중 날짜는 2027-01-01까지 있습니다"),
        "{out}"
    );
    let out = go(
        data.as_bytes(),
        &Spec {
            days: text("끝-시작"),
            wheres: text("days<0"),
            count: true,
            ..spec()
        },
    );
    assert!(out.contains("수\n1\n"), "{out}");
}

#[test]
fn 비율은_반올림하고_0으로_나누면_비운다() {
    let data = "g,n,d,s\na,1,3,ok\na,1,0,no\nb,5,0,no\n";
    let out = go(
        data.as_bytes(),
        &Spec {
            by: text("g"),
            ratio: vec!["r=sum(n)/sum(d)".into(), "c=count(s=ok)/count()".into()],
            percent: text("sum(n)/sum(d)"),
            ..spec()
        },
    );
    assert_eq!(lines(&out)[1], "g\tr\tc\tsum(n)/sum(d)");
    assert_eq!(lines(&out)[2], "a\t0.6667\t0.5000\t66.67%");
    assert_eq!(lines(&out)[3], "b\t-\t0.0000\t-");
    for bad in [
        "sum(n)",
        "avg(n)/count()",
        "sum()/count()",
        "count(n)/count()",
    ] {
        let e = run(
            Cursor::new(data.as_bytes()),
            1,
            &Spec {
                ratio: text(bad),
                ..spec()
            },
            Limits::default(),
        );
        assert!(e.is_err(), "{bad}: {e:?}");
    }
}

#[test]
fn 둘째_표와_여럿과_여럿은_한도에서_멈춘다() {
    let many = format!("k,v\n{}", "a,1\n".repeat(2000));
    let spec = Spec {
        join: Some("b".into()),
        on: text("k"),
        count: true,
        sum: text("2.v"),
        ..spec()
    };
    let small = Limits {
        held: 10_000,
        ..Limits::default()
    };
    let e = join_with(&[many.as_bytes()], many.as_bytes(), &spec, small).unwrap_err();
    assert!(e.contains("MB를 넘어"), "{e}");
    let quick = Limits {
        time: Duration::from_millis(100),
        ..Limits::default()
    };
    let wide = format!("k,v\n{}", "a,1\n".repeat(200_000));
    let started = Instant::now();
    let e = join_with(&[many.as_bytes()], wide.as_bytes(), &spec, quick).unwrap_err();
    assert!(e.contains("시간 한도"), "{e}");
    assert!(started.elapsed() < Duration::from_secs(20));
}

#[cfg(windows)]
#[test]
fn 둘째_표는_cp949도_읽는다() {
    let second = b"\xc0\xcc\xb8\xa7,\xb0\xaa\n\xb0\xa1,1\n";
    let out = join_with(
        &["고객\n가\n".as_bytes()],
        second,
        &Spec {
            join: Some("b".into()),
            on: text("고객=이름"),
            sum: text("값"),
            ..spec()
        },
        Limits::default(),
    )
    .unwrap();
    assert!(out.contains("CP949"), "{out}");
    assert!(out.contains("합(값)\n1\n"), "{out}");
}
