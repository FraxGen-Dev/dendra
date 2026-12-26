use std::collections::HashMap;
use std::path::Path;

use dendra_core::lang::Lang;
use dendra_core::personal::names::said;

const BAD: [&str; 5] = [".md", "company/", "roles/", "services/", "board/"];

const PAGE_OK: [&str; 2] = ["/api/", ".md-"];

const RUST_OK: &[(&str, &str)] = &[
    ("사람에게 하는 답에는 다음을 적지 않는다", "에이전트 지시문"),
    ("회사 규칙은 말투가 아니라 뜻으로", "에이전트 지시문"),
    ("이 세션이 작업하는 카드는", "에이전트 지시문"),
    ("필요할 때 읽는 규칙", "에이전트 지시문(파일을 읽어야 한다)"),
    (
        "작업 폴더가 회사 지식이다. 필요한 파일은",
        "에이전트 지시문(파일을 읽어야 한다)",
    ),
    ("당신은 이 회사의 지식을 돌보는", "모델에게 묻는 글"),
    ("사람이 정한 규칙 넣기", "모델에게 묻는 글"),
    ("폴폴이 보낸 최신화입니다", "에이전트에게 보내는 글"),
    (
        "역할로 맡았다. 앞 카드",
        "에이전트에게 보내는 글(파일을 읽어야 한다)",
    ),
    ("-hr-plan.md", "기록 파일 이름의 꼬리. 글이 아니다"),
    ("-인력계획.md", "기록 파일 이름의 꼬리. 글이 아니다"),
    (
        "{roles}/{dir}/role.md",
        "자리를 채운 뒤의 경로를 보낼 때 바꾼다",
    ),
    (
        "~/.claude/CLAUDE.md",
        "사람의 개인 파일 자리. 그 파일을 열어야 한다",
    ),
];

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn bad(s: &str) -> bool {
    BAD.iter().any(|b| s.contains(b))
}

fn literals(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in src.lines() {
        let t = line.trim_start();
        if t.starts_with("//") || t.starts_with('*') || t.starts_with("/*") || t.starts_with("<!--")
        {
            continue;
        }
        let mut chars = line.chars().peekable();
        let mut prev = ' ';
        while let Some(c) = chars.next() {
            if c == '/' && chars.peek() == Some(&'/') && prev.is_whitespace() {
                break;
            }
            if c == '\'' || c == '"' || c == '`' {
                let mut s = String::new();
                while let Some(d) = chars.next() {
                    if d == '\\' {
                        s.extend(chars.next());
                    } else if d == c {
                        break;
                    } else {
                        s.push(d);
                    }
                }
                out.push(s);
            }
            prev = c;
        }
    }
    out
}

#[test]
fn page_texts_have_no_file_paths() {
    let mut found = Vec::new();
    for f in std::fs::read_dir(root().join("src/web/page"))
        .unwrap()
        .flatten()
    {
        let p = f.path();
        if !matches!(p.extension().and_then(|e| e.to_str()), Some("js" | "html")) {
            continue;
        }
        for s in literals(&std::fs::read_to_string(&p).unwrap()) {
            if bad(&s) && !PAGE_OK.iter().any(|ok| s.contains(ok)) {
                found.push(format!("{}: {s}", p.file_name().unwrap().to_string_lossy()));
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}

fn keys(src: &str) -> Vec<String> {
    let src = src.split("#[cfg(test)]\nmod tests").next().unwrap_or(src);
    let mut out = Vec::new();
    for (mac, skip) in [("t!(", 0), ("t_in!(", 1)] {
        for (at, _) in src.match_indices(mac) {
            if src[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                continue;
            }
            let mut rest = &src[at + mac.len()..];
            if skip == 1 {
                let Some(comma) = rest.find(',') else {
                    continue;
                };
                rest = &rest[comma + 1..];
            }
            let Some(body) = rest.trim_start().strip_prefix('"') else {
                continue;
            };
            let mut s = String::new();
            let mut chars = body.chars().peekable();
            while let Some(c) = chars.next() {
                match c {
                    '"' => break,
                    '\\' => match chars.next() {
                        Some('n') => s.push('\n'),
                        Some('\n') => {
                            while chars.peek().is_some_and(|c| c.is_whitespace()) {
                                chars.next();
                            }
                        }
                        Some(d) => s.push(d),
                        None => {}
                    },
                    c => s.push(c),
                }
            }
            out.push(s);
        }
    }
    out
}

fn sources(dir: &Path, out: &mut Vec<String>) {
    for f in std::fs::read_dir(dir).unwrap().flatten() {
        let p = f.path();
        let name = f.file_name().to_string_lossy().into_owned();
        if p.is_dir() {
            if name != "tests" {
                sources(&p, out);
            }
        } else if name.ends_with(".rs") && !name.ends_with("tests.rs") {
            out.push(std::fs::read_to_string(p).unwrap().replace("\r\n", "\n"));
        }
    }
}

#[test]
fn daemon_texts_shown_on_the_web_have_no_file_paths() {
    let mut en: HashMap<String, String> = HashMap::new();
    for f in std::fs::read_dir(root().join("../dendra-core/lang/en"))
        .unwrap()
        .flatten()
    {
        let text = std::fs::read_to_string(f.path()).unwrap();
        en.extend(serde_json::from_str::<HashMap<String, String>>(&text).unwrap());
    }
    let mut src = Vec::new();
    sources(&root().join("src"), &mut src);
    sources(&root().join("../dendra-core/src"), &mut src);
    let mut found = Vec::new();
    for key in src.iter().flat_map(|s| keys(s)) {
        if !bad(&key) || RUST_OK.iter().any(|(part, _)| key.contains(part)) {
            continue;
        }
        for (l, text) in [(Lang::Ko, Some(&key)), (Lang::En, en.get(&key))] {
            let Some(text) = text else { continue };
            let shown = said(l, None, text);
            if bad(&shown) {
                found.push(shown);
            }
        }
    }
    found.sort();
    found.dedup();
    assert!(found.is_empty(), "{found:#?}");
}
