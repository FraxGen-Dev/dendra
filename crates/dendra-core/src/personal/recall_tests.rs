use super::*;
use crate::lang::Lang;

fn mcp_of(p: &crate::adapter::SessionProfile) -> Value {
    serde_json::from_str(&std::fs::read_to_string(p.mcp_config_file.as_ref().unwrap()).unwrap())
        .unwrap()
}

#[test]
fn dendra_도구만_처음부터_싣는다() {
    let w = World::new("처음부터 싣기");
    let api = LocalApi {
        dndr: w.data.join(crate::paths::native(r"agent-bin\dndr.exe")),
        data: w.data.clone(),
        node: 4,
        works: vec![(5, "값 확인".into())],
        ..Default::default()
    };
    write(
        &w.repo
            .join(crate::paths::native(r"company\session\mcp.json")),
        r#"{"mcpServers": {"company-docs": {"command": "docs.exe"}}}"#,
    );
    role_file(&w.repo, "writer", "문서", "읽기, 쓰기, 밖으로 보내기");
    let law = crate::law::NodeLaw::of(&w.repo, &["문서".into()]).unwrap();
    let (p, _) = compose_full(
        &w.data,
        Some(&w.repo),
        "claude",
        Some(&w.home),
        None,
        Some(&api),
        Some(&law),
    )
    .unwrap();
    let mcp = mcp_of(&p);
    assert_eq!(
        mcp["mcpServers"]["dendra"]["alwaysLoad"],
        json!(true),
        "{mcp}"
    );
    for (name, server) in mcp["mcpServers"].as_object().unwrap() {
        assert_eq!(
            server.get("alwaysLoad").is_some(),
            name == "dendra",
            "{mcp}"
        );
    }
}

#[test]
fn 찾기는_무엇을_다_봤는지_적고_잘린_줄을_알린다() {
    use crate::lang::Lang;
    use crate::personal::index;
    let long = "긴 설명 ".repeat(80);
    let files = vec![(
        "company/facts.md".to_string(),
        format!("- 환불 기한: 7일\n- 배송 안내: {long}\n"),
    )];
    let x = index::build(Lang::Ko, &files, &[]);
    let found = x.find(Lang::Ko, &["환불".to_string()]);
    assert!(found[0].contains("전부에서 찾은 것"), "{found:?}");
    assert!(
        found[0].contains("보고서는 여기서 보지 않는다"),
        "{found:?}"
    );
    assert!(found[1].ends_with("(company/facts.md)"), "{found:?}");
    assert!(!found[1].contains("잘림"), "{found:?}");
    let found = x.find(Lang::Ko, &["배송".to_string()]);
    assert!(found[1].contains("[잘림"), "{found:?}");
    let none = x.find(Lang::Ko, &["xyz".to_string()]);
    assert!(none[0].contains("파일에서 다시 찾지 않는다"), "{none:?}");
}

#[test]
fn 상한을_넘는_회사에서는_글자로_상관없는_줄로_채우지_않는다() {
    use crate::lang::Lang;
    use crate::personal::index;
    use crate::personal::pick::Query;
    let mut facts: String = (0..300)
        .map(|n| format!("- 항목 {n}: 값 {n}번 설명을 조금 길게 적는다\n"))
        .collect();
    facts.push_str("- 환불 기한: 7일\n");
    let x = index::build(Lang::Ko, &[("company/facts.md".into(), facts)], &[]);
    let mut job = Query::default();
    job.add_message("환불해 달래");
    let scope = index::Scope::default();
    let picked = x.pick_with(&job, &index::Outer::default(), &scope, index::BUDGET);
    assert_eq!(picked.len(), 1, "{picked:?}");
    let near = x.by_meaning(std::slice::from_ref(&job), &scope);
    let picked = x.pick(&job, &scope, index::BUDGET);
    assert!(
        picked.len() > 1 && picked.len() <= 1 + near.len() && near.len() <= 100,
        "{picked:?}"
    );
    let few = index::build(
        Lang::Ko,
        &[(
            "company/facts.md".into(),
            "- 가: 1\n- 환불 기한: 7일\n".into(),
        )],
        &[],
    );
    let picked = few.pick(&job, &index::Scope::default(), index::BUDGET);
    assert_eq!(picked.len(), 2, "상한 안이면 다 싣는다: {picked:?}");
}

#[test]
fn a_common_phrase_does_not_bury_the_only_line_for_another_word() {
    let mut text = String::from("- 데모 계정: 데모는 TEST원 계정으로 한다\n");
    for n in 0..60 {
        text.push_str(&format!("- 모음 {n}: 화면 캡처 모음은 {n}번 선반에 둔다\n"));
    }
    let x = index::build(Lang::Ko, &[("company/facts.md".to_string(), text)], &[]);
    let words = ["시연", "데모", "화면 캡처"].map(String::from);
    let lines = x.find(Lang::Ko, &words);
    assert!(
        lines.iter().take(4).any(|l| l.contains("TEST원")),
        "{lines:?}"
    );
    assert!(
        lines.last().is_some_and(|l| l.contains("보이지 않았다")),
        "{lines:?}"
    );
}

#[test]
fn neighbours_follow_only_in_short_files() {
    let note = |rows: usize| -> String {
        (0..rows)
            .map(|n| match n {
                3 => "- 환불은 이레 안에 한다\n".to_string(),
                4 => "- 뜯은 교재는 빼고 돌려준다\n".to_string(),
                _ => format!("- 토막 {n}\n"),
            })
            .collect()
    };
    let found = |rows: usize| {
        let x = index::build(
            Lang::Ko,
            &[("services/shop/guide.md".to_string(), note(rows))],
            &[],
        );
        let scope = index::Scope::default();
        let ranked = x.rank_with(
            &[crate::personal::pick::Query::words("환불")],
            &index::Outer::default(),
            &scope,
        );
        x.follow(&ranked, &scope)
    };
    assert!(found(8).contains(&4), "{:?}", found(8));
    assert!(!found(80).contains(&4), "{:?}", found(80));
}
