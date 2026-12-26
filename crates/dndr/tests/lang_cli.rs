#[path = "../../dendra-core/src/scratch.rs"]
mod scratch;

use std::path::Path;
use std::process::{Command, Output};

use scratch::Scratch;

fn dndr(dir: &Path, lang: Option<&str>, args: &[&str]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_dndr"));
    c.arg("--data-dir")
        .arg(dir)
        .args(args)
        .env_remove("DENDRA_JOB")
        .env_remove("DENDRA_HOME");
    match lang {
        Some(l) => c.env("DENDRA_LANG", l),
        None => c.env_remove("DENDRA_LANG"),
    };
    c.output().expect("dndr 실행")
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn hangul(s: &str) -> bool {
    s.replace("한국어", "")
        .chars()
        .any(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c) || ('\u{3131}'..='\u{318E}').contains(&c))
}

fn hangul_lines(s: &str, dir: &Path) -> Vec<String> {
    let d = dir.display().to_string();
    s.lines()
        .map(|l| l.replace(&d, "<dir>"))
        .filter(|l| hangul(l))
        .collect()
}

#[test]
fn 영어_화면_말이면_도움말과_오류와_상태가_영어다() {
    let root = Scratch::new("말 영어 명령");
    let dir = root.path().join(r"데이터 폴더\안쪽");

    let o = dndr(&dir, Some("en"), &["--help"]);
    assert!(o.status.success());
    let help = out(&o);
    assert!(help.starts_with("Usage: dndr"), "{help}");
    assert!(help.contains("lang"), "{help}");
    assert!(
        hangul_lines(&help, &dir).is_empty(),
        "{:#?}",
        hangul_lines(&help, &dir)
    );
    let groups: Vec<String> = help
        .lines()
        .filter(|l| l.starts_with("  ") && !l.starts_with("   "))
        .filter_map(|l| l.split_whitespace().next().map(str::to_string))
        .filter(|w| w.chars().all(|c| c.is_ascii_lowercase()))
        .collect();
    assert!(groups.len() >= 18, "{groups:?}");
    for g in &groups {
        let o = dndr(&dir, Some("en"), &["help", g]);
        assert!(o.status.success(), "{g}: {}", err(&o));
        let h = out(&o);
        assert!(h.contains("Usage:"), "{g}: {h}");
        assert!(
            hangul_lines(&h, &dir).is_empty(),
            "{g}: {:#?}",
            hangul_lines(&h, &dir)
        );
    }
    let card = out(&dndr(&dir, Some("en"), &["help", "card"]));
    assert!(card.contains("card move <number> <state>"), "{card}");
    assert!(
        card.contains("waiting, doing, review, blocked, done"),
        "{card}"
    );

    let o = dndr(&dir, Some("en"), &["--no-start", "card", "fly"]);
    assert_eq!(o.status.code(), Some(2));
    let e = err(&o);
    assert!(e.contains("dndr: "), "{e}");
    assert!(
        hangul_lines(&e, &dir).is_empty(),
        "{:#?}",
        hangul_lines(&e, &dir)
    );
    let o = dndr(&dir, Some("en"), &["no-such-target"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(hangul_lines(&err(&o), &dir).is_empty(), "{}", err(&o));

    let o = dndr(&dir, Some("en"), &["status"]);
    assert_eq!(o.status.code(), Some(3), "{}", err(&o));
    let all = format!("{}{}", out(&o), err(&o));
    assert!(
        hangul_lines(&all, &dir).is_empty(),
        "{:#?}",
        hangul_lines(&all, &dir)
    );

    let o = dndr(&dir, Some("en"), &["lang"]);
    assert!(o.status.success(), "{}", err(&o));
    let l = out(&o);
    assert!(l.contains("English (en)"), "{l}");
    assert!(l.contains("DENDRA_LANG=en"), "{l}");
    assert!(l.contains("ko (한국어)"), "{l}");
    assert!(hangul_lines(&l, &dir).is_empty(), "{l}");
    let o = dndr(&dir, Some("en"), &["lang", "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["lang"], "en");
    assert_eq!(v["source"], "env");
    assert!(v["saved"].is_null(), "{v}");
}

#[test]
fn 저장한_말을_환경_변수가_없는_다음_명령이_따른다() {
    let root = Scratch::new("말 저장 명령");
    let dir = root.path().join(r"데이터 폴더\안쪽");

    let o = dndr(&dir, None, &["lang", "en"]);
    assert!(o.status.success(), "{}", err(&o));
    assert!(out(&o).contains("English (en)"), "{}", out(&o));
    assert_eq!(
        std::fs::read_to_string(dir.join("language"))
            .unwrap()
            .trim(),
        "en"
    );
    let o = dndr(&dir, None, &["--help"]);
    assert!(out(&o).starts_with("Usage: dndr"), "{}", out(&o));
    let v: serde_json::Value =
        serde_json::from_slice(&dndr(&dir, None, &["lang", "--json"]).stdout).unwrap();
    assert_eq!(
        (v["lang"].as_str(), v["source"].as_str()),
        (Some("en"), Some("setting"))
    );

    let o = dndr(&dir, None, &["lang", "ko"]);
    assert!(o.status.success(), "{}", err(&o));
    assert!(out(&o).contains("한국어 (ko)"), "{}", out(&o));
    let o = dndr(&dir, None, &["--help"]);
    assert!(out(&o).starts_with("사용법: dndr"), "{}", out(&o));
    let o = dndr(&dir, None, &["status"]);
    assert_eq!(o.status.code(), Some(3));
    assert!(err(&o).contains("데몬이 실행 중이 아닙니다"), "{}", err(&o));
    let o = dndr(&dir, None, &["lang"]);
    assert!(out(&o).contains("저장한 설정"), "{}", out(&o));

    let o = dndr(&dir, Some("en"), &["lang", "en"]);
    assert!(o.status.success());
    assert!(err(&o).contains("DENDRA_LANG"), "{}", err(&o));
    assert!(hangul_lines(&err(&o), &dir).is_empty(), "{}", err(&o));
    let o = dndr(&dir, Some("en"), &["lang", "ko"]);
    assert!(o.status.success());
    assert!(err(&o).contains("DENDRA_LANG=en"), "{}", err(&o));
    assert_eq!(
        std::fs::read_to_string(dir.join("language"))
            .unwrap()
            .trim(),
        "ko"
    );

    let o = dndr(&dir, Some("en"), &["lang", "fr"]);
    assert_eq!(o.status.code(), Some(2));

    let mut c = Command::new(env!("CARGO_BIN_EXE_dndr"));
    let o = c
        .arg("--data-dir")
        .arg(&dir)
        .args(["lang", "en"])
        .env("DENDRA_JOB", "dendra-test-job")
        .env("DENDRA_LANG", "en")
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(1), "{}", err(&o));
    assert!(hangul_lines(&err(&o), &dir).is_empty(), "{}", err(&o));
    assert_eq!(
        std::fs::read_to_string(dir.join("language"))
            .unwrap()
            .trim(),
        "ko"
    );
    let o = Command::new(env!("CARGO_BIN_EXE_dndr"))
        .arg("--data-dir")
        .arg(&dir)
        .args(["lang"])
        .env("DENDRA_JOB", "dendra-test-job")
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", err(&o));
}
