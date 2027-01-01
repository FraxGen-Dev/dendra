use std::sync::Arc;
use std::time::Duration;

use dendra_core::lang::Lang;
use dendra_core::personal::company::Rule;
use dendra_core::personal::embed::{self, Embed, Model};
use dendra_core::personal::index;

struct Same;
impl Model for Same {
    fn embed(&self, texts: &[String], _: Duration) -> Result<Vec<Vec<f32>>, String> {
        let near = |t: &String| !t.contains("팀장이 본다");
        let one = |t| {
            (0..768)
                .map(|n| if near(t) || n % 2 == 0 { 1.0 } else { -1.0 })
                .collect()
        };
        Ok(texts.iter().map(one).collect())
    }
}

fn rules(x: &index::Index) -> usize {
    x.find(Lang::Ko, &["견적 갈래".to_string()])
        .iter()
        .filter(|l| l.starts_with("- [규칙"))
        .count()
}

#[test]
fn an_old_answer_stays_right_behind_the_last_one() {
    let card = |n: u32, title: &str, day: u32, result: &str| {
        let text = format!(
            "# {n:03} {title}\n\n- 상태: 완료\n\n## 기록\n\n- 2026-12-{day:02}: 결과 한 줄: {result}\n"
        );
        (format!("board/cards/{n:03}-a.md"), text)
    };
    let week = "이번 주에 먼저 챙길 것 세 가지";
    let mut files = vec![
        card(1, week, 1, "첫째는 배포 점검"),
        card(2, week, 8, "첫째는 견적 메일"),
    ];
    let lines: String = (1..30)
        .map(|n| format!("- 견적 {n}번 갈래는 팀장이 본다\n"))
        .collect();
    let quotes = Rule {
        path: "company/rules/quotes.md".into(),
        body: format!("# 견적\n\n{lines}"),
        title: "견적".into(),
        required: false,
        when: None,
    };
    files.extend((3..43).map(|n| card(n, &format!("손님 {n}의 일"), 9, &format!("{n}번을 챙김"))));
    let x = index::build(Lang::Ko, &files, &[quotes]);

    let dir = std::env::temp_dir().join(format!("dndr 옛 답 {}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let model = Embed::open(Box::new(Same), dir.join("셈.bin"));
    model.fill(&x.items, &|| true).unwrap();

    let ask = ["먼저 챙길 것 배포 점검".to_string()];
    let places = || {
        let found = x.find(Lang::Ko, &ask);
        let at = |w: &str| found.iter().position(|l| l.contains(w));
        (at("견적 메일"), at("배포 점검"), found.len())
    };
    let off = places();
    embed::set(Some(Arc::new(model)));
    let on = places();
    let many = rules(&x);
    embed::set(None);
    let few = rules(&x);
    let _ = std::fs::remove_dir_all(dir);

    assert!(
        few > 0 && many >= few,
        "규칙이 밀려났다: 끔 {few}, 켬 {many}"
    );
    assert!(on.2 > off.2, "모델이 더한 줄이 없다: {off:?} {on:?}");
    for (last, old, _) in [off, on] {
        assert_eq!(old, last.map(|n| n + 1), "끔 {off:?}, 켬 {on:?}");
        assert!(last.is_some());
    }
}
