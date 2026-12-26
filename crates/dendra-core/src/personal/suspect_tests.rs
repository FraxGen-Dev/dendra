use super::index::{self, Index};
use super::suspect::{self, Status};
use crate::lang::Lang;

fn built(lines: &[&str], more: &[(&str, &str)]) -> Index {
    let facts: String = lines
        .iter()
        .enumerate()
        .map(|(i, l)| format!("- 줄{i}: {l}\n"))
        .collect();
    let mut files = vec![("company/facts.md".to_string(), facts)];
    files.extend(more.iter().map(|(p, t)| (p.to_string(), t.to_string())));
    index::build(Lang::Ko, &files, &[])
}

fn similar(x: &Index, i: usize) -> Vec<String> {
    x.similar(i, suspect::SIMILAR)
        .into_iter()
        .map(|j| x.items[j].text.clone())
        .collect()
}

#[test]
fn 비슷한_줄을_후보로_내고_가장_가까운_것이_앞이다() {
    let x = built(
        &[
            "환불 접수 기한은 7일",
            "점심 식대는 하루 9000원",
            "이제 환불 접수 기한은 14일",
        ],
        &[],
    );
    assert!(similar(&x, 2)[0].contains("7일"), "{:?}", similar(&x, 2));
}

#[test]
fn 값이_글자까지_같은_줄은_후보가_아니라_겹침이다() {
    let x = built(&["환불 접수 기한은 7일", "환불 접수 기한은 7일"], &[]);
    assert!(similar(&x, 1).is_empty());
    assert_eq!(suspect::repeats(&x.items), 1);
}

#[test]
fn 한_결정의_줄끼리는_후보가_아니다() {
    let x = built(
        &[],
        &[(
            "company/decisions/0001-a.md",
            "# 값\n\n- 구독 가격은 월 9900원\n- 상위 구독 가격은 월 12900원\n",
        )],
    );
    assert!(similar(&x, 0).is_empty());
}

#[test]
fn 가리지_않은_쌍은_표시하지_않는다() {
    let x = built(&["환불 접수 기한은 7일", "환불 접수 기한은 14일"], &[]);
    assert!(x.changed.is_empty());
    assert!(x.items.iter().all(|i| i.mark.is_none()));
}

fn with(status: Status) -> Index {
    let (a, b) = ("줄0: 환불 접수 기한은 7일", "줄1: 환불 접수 기한은 14일");
    let checked = format!(
        "# 가려 본 것\n\n{}\n",
        suspect::checked_line("2026-12-26", status, a, b)
    );
    built(
        &["환불 접수 기한은 7일", "환불 접수 기한은 14일"],
        &[("company/checked.md", &checked)],
    )
}

#[test]
fn 확인_중인_쌍은_빼지_않고_표시하며_새_줄이_앞에_온다() {
    let x = with(Status::Wait);
    let lines = x.find(Lang::Ko, &["환불 접수 기한".to_string()]);
    let at = |s: &str| lines.iter().position(|l| l.contains(s)).unwrap();
    assert!(at("14일") < at("7일"), "{lines:?}");
    assert!(lines[at("기한은 7일")].contains("바뀌었는지 확인 중: 줄1"));
    assert!(lines[at("기한은 7일")].contains("· 지금]"));
}

#[test]
fn 둘_다_맞다고_한_쌍은_표시하지_않고_기억한다() {
    let x = with(Status::Both);
    assert!(x.changed.is_empty());
    assert_eq!(x.both.len(), 1);
}

#[test]
fn 더한_다른_말로_찾는다() {
    let x = built(&["이제 환불 접수 기한은 14일 (다른 말: 반품마감)"], &[]);
    let lines = x.find(Lang::Ko, &["반품마감".to_string()]);
    assert!(lines.iter().any(|l| l.contains("14일")), "{lines:?}");
}
