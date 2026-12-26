use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::*;

#[test]
fn 말_이름을_읽는다() {
    for (s, l) in [
        ("en", Lang::En),
        ("EN", Lang::En),
        ("en-US", Lang::En),
        ("en_US.UTF-8", Lang::En),
        ("english", Lang::En),
        ("ko", Lang::Ko),
        ("ko_KR.UTF-8", Lang::Ko),
        ("ko-KR", Lang::Ko),
        ("한국어", Lang::Ko),
        (" korean ", Lang::Ko),
    ] {
        assert_eq!(Lang::parse(s), Some(l), "{s}");
    }
    for s in ["", "kor", "eng", "fr", "C", "C.UTF-8", "kot"] {
        assert_eq!(Lang::parse(s), None, "{s}");
    }
}

#[test]
fn 자리_표시를_채운다() {
    let n = 3;
    assert_eq!(fill("카드 {n}개", &[("n", &n)]), "카드 3개");
    assert_eq!(fill("{a}{b}{a}", &[("a", &"x"), ("b", &1)]), "x1x");
    assert_eq!(fill("{repo_path} {n} {", &[("n", &n)]), "{repo_path} 3 {");
    assert_eq!(fill("{}{ n}", &[("n", &n)]), "{}{ n}");
    assert_eq!(fill("{한글}", &[("한글", &"값")]), "값");
    assert_eq!(placeholders("{a} {b} {a} {} {x y}"), ["a", "b"]);
}

#[test]
fn 매크로가_화면_말을_따른다() {
    with(Lang::Ko, || {
        assert_eq!(crate::t!("저장했습니다"), "저장했습니다");
        assert_eq!(crate::t!("카드 {no} 시험", no = 7), "카드 7 시험");
    });
    with(Lang::En, || {
        assert_eq!(crate::t!("표에 없는 원문 시험"), "표에 없는 원문 시험");
        assert_eq!(
            crate::t_in!(Lang::Ko, "카드 {no} 시험", no = 7),
            "카드 7 시험"
        );
    });
    let before = ui();
    with(Lang::En, || with(Lang::Ko, || assert_eq!(ui(), Lang::Ko)));
    assert_eq!(ui(), before);
}

#[test]
fn 설정_파일을_저장하고_읽는다() {
    let dir = std::env::temp_dir().join(format!("dendra 시험 말 {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    assert_eq!(saved(&dir), None);
    save(&dir, Lang::Ko).unwrap();
    assert_eq!(saved(&dir), Some(Lang::Ko));
    save(&dir, Lang::En).unwrap();
    assert_eq!(saved(&dir), Some(Lang::En));
    std::fs::write(dir.join(SETTING_FILE), "fr\n").unwrap();
    assert_eq!(saved(&dir), None);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn 지식_저장소_말은_기록이_없으면_한국어다() {
    let dir = std::env::temp_dir().join(format!("dendra 시험 저장소 말 {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join(".dendra")).unwrap();
    assert_eq!(repo(&dir), Lang::Ko);
    std::fs::write(dir.join(REPO_RECORD), r#"{"skeleton":"2"}"#).unwrap();
    assert_eq!(repo(&dir), Lang::Ko);
    std::fs::write(dir.join(REPO_RECORD), r#"{"skeleton":"2","lang":"en"}"#).unwrap();
    assert_eq!(repo(&dir), Lang::En);
    std::fs::write(dir.join(REPO_RECORD), r#"{"lang":"fr"}"#).unwrap();
    assert_eq!(repo(&dir), Lang::Ko);
    std::fs::write(dir.join(REPO_RECORD), "깨진 JSON").unwrap();
    assert_eq!(repo(&dir), Lang::Ko);
    std::fs::remove_dir_all(&dir).unwrap();
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn walk(dir: &Path, ext: &[&str], out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut v: Vec<_> = rd.flatten().collect();
    v.sort_by_key(|e| e.file_name());
    for e in v {
        let p = e.path();
        if p.is_dir() {
            walk(&p, ext, out);
        } else if p
            .extension()
            .and_then(|x| x.to_str())
            .is_some_and(|x| ext.contains(&x))
        {
            out.push(p);
        }
    }
}

fn ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn rust_str(s: &[char], mut i: usize) -> Option<(String, usize)> {
    if s.get(i) == Some(&'r') {
        i += 1;
        let mut hashes = 0;
        while s.get(i) == Some(&'#') {
            hashes += 1;
            i += 1;
        }
        if s.get(i) != Some(&'"') {
            return None;
        }
        i += 1;
        let mut out = String::new();
        loop {
            let c = *s.get(i)?;
            if c == '"' && (0..hashes).all(|h| s.get(i + 1 + h) == Some(&'#')) {
                return Some((out, i + 1 + hashes));
            }
            out.push(c);
            i += 1;
        }
    }
    if s.get(i) != Some(&'"') {
        return None;
    }
    i += 1;
    let mut out = String::new();
    loop {
        let c = *s.get(i)?;
        match c {
            '"' => return Some((out, i + 1)),
            '\\' => {
                let e = *s.get(i + 1)?;
                i += 2;
                match e {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => out.push('\r'),
                    '0' => out.push('\0'),
                    '\\' => out.push('\\'),
                    '"' => out.push('"'),
                    '\'' => out.push('\''),
                    '\n' | '\r' => {
                        while s.get(i).is_some_and(|c| c.is_whitespace()) {
                            i += 1;
                        }
                    }
                    'u' => {
                        // \u{XXXX}
                        let close = (i..s.len()).find(|&j| s[j] == '}')?;
                        let hex: String = s[i + 1..close].iter().collect();
                        out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                        i = close + 1;
                    }
                    'x' => {
                        let hex: String = s[i..i + 2].iter().collect();
                        out.push(char::from(u8::from_str_radix(&hex, 16).ok()?));
                        i += 2;
                    }
                    _ => return None,
                }
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
}

fn rust_keys(src: &str, file: &str, keys: &mut BTreeMap<String, String>, bad: &mut Vec<String>) {
    let s: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut line = 1;
    while i < s.len() {
        let c = s[i];
        if c == '\n' {
            line += 1;
        }
        if c == '/' && s.get(i + 1) == Some(&'/') {
            while i < s.len() && s[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && s.get(i + 1) == Some(&'*') {
            let mut depth = 0;
            while i < s.len() {
                if s[i] == '/' && s.get(i + 1) == Some(&'*') {
                    depth += 1;
                    i += 2;
                } else if s[i] == '*' && s.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    if s[i] == '\n' {
                        line += 1;
                    }
                    i += 1;
                }
            }
            continue;
        }
        let prev_ident = i > 0 && ident(s[i - 1]);
        if (c == '"' || (c == 'r' && !prev_ident && matches!(s.get(i + 1), Some('"' | '#'))))
            && let Some((_, end)) = rust_str(&s, i)
        {
            line += s[i..end].iter().filter(|c| **c == '\n').count();
            i = end;
            continue;
        }
        if c == 'b' && !prev_ident && matches!(s.get(i + 1), Some('"' | 'r')) {
            i += 1;
            continue;
        }
        if c == '\'' {
            if s.get(i + 1) == Some(&'\\') {
                i += 2;
                while i < s.len() && s[i] != '\'' {
                    i += 1;
                }
                i += 1;
                continue;
            }
            if s.get(i + 2) == Some(&'\'') {
                i += 3;
                continue;
            }
            i += 1;
            continue;
        }
        if !prev_ident && (c == 't' || c == 'k') {
            let rest: String = s[i..(i + 6).min(s.len())].iter().collect();
            let (is_in, skip) = if rest.starts_with("t!(") || rest.starts_with("ko!(") {
                (false, if c == 'k' { 4 } else { 3 })
            } else if rest.starts_with("t_in!(") {
                (true, 6)
            } else {
                i += 1;
                continue;
            };
            let mut j = i + skip;
            if is_in {
                let mut depth = 0i32;
                while j < s.len() {
                    match s[j] {
                        '(' | '[' | '{' => depth += 1,
                        ')' | ']' | '}' => depth -= 1,
                        ',' if depth == 0 => break,
                        _ => {}
                    }
                    j += 1;
                }
                j += 1;
            }
            while j < s.len() && s[j].is_whitespace() {
                j += 1;
            }
            match rust_str(&s, j) {
                Some((v, end)) => {
                    keys.entry(v).or_insert_with(|| format!("{file}:{line}"));
                    i = end;
                }
                None => {
                    bad.push(format!("{file}:{line}"));
                    i = j;
                }
            }
            continue;
        }
        i += 1;
    }
}

fn js_str(s: &[char], mut i: usize) -> Option<(String, usize)> {
    let q = *s.get(i)?;
    if q != '\'' && q != '"' {
        return None;
    }
    i += 1;
    let mut out = String::new();
    loop {
        let c = *s.get(i)?;
        if c == q {
            return Some((out, i + 1));
        }
        if c == '\n' {
            return None;
        }
        if c == '\\' {
            let e = *s.get(i + 1)?;
            i += 2;
            match e {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                '\\' => out.push('\\'),
                '\'' => out.push('\''),
                '"' => out.push('"'),
                'u' => {
                    let hex: String = s.get(i..i + 4)?.iter().collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                    i += 4;
                }
                _ => return None,
            }
            continue;
        }
        out.push(c);
        i += 1;
    }
}

fn js_keys(src: &str, file: &str, keys: &mut BTreeMap<String, String>, bad: &mut Vec<String>) {
    for (n, l) in src.lines().enumerate() {
        let tl = l.trim_start();
        if tl.starts_with("//") || tl.starts_with('*') || tl.starts_with("/*") {
            continue;
        }
        let s: Vec<char> = l.chars().collect();
        let mut i = 0;
        while i + 2 < s.len() {
            if s[i] == 't'
                && s[i + 1] == '('
                && (i == 0 || !(ident(s[i - 1]) || s[i - 1] == '.' || s[i - 1] == '$'))
            {
                let mut j = i + 2;
                while j < s.len() && s[j] == ' ' {
                    j += 1;
                }
                if matches!(s.get(j), Some('\'' | '"')) {
                    match js_str(&s, j) {
                        Some((v, end)) => {
                            keys.entry(v).or_insert_with(|| format!("{file}:{}", n + 1));
                            i = end;
                            continue;
                        }
                        None => bad.push(format!("{file}:{}", n + 1)),
                    }
                } else if s.get(j) == Some(&'`') {
                    bad.push(format!("{file}:{} (t(`…`)는 쓰지 않는다)", n + 1));
                }
            }
            i += 1;
        }
    }
}

fn html_keys(src: &str, file: &str, keys: &mut BTreeMap<String, String>) {
    let mut rest = src;
    while let Some(i) = rest.find("{{") {
        let after = &rest[i + 2..];
        let Some(j) = after.find("}}") else { break };
        keys.entry(after[..j].to_string())
            .or_insert_with(|| file.to_string());
        rest = &after[j + 2..];
    }
}

struct Sources {
    rust: BTreeMap<String, String>,
    web: BTreeMap<String, String>,
    bad: Vec<String>,
}

fn sources() -> Sources {
    let r = root();
    let mut files = Vec::new();
    for c in ["dendra-core", "dendra-daemon", "dndr"] {
        walk(&r.join("crates").join(c).join("src"), &["rs"], &mut files);
        walk(
            &r.join("crates").join(c).join("examples"),
            &["rs"],
            &mut files,
        );
    }
    let mut rust = BTreeMap::new();
    let mut bad = Vec::new();
    for f in &files {
        let name = f.strip_prefix(&r).unwrap_or(f).display().to_string();
        let unix = name.replace('\\', "/");
        if unix == "crates/dendra-core/src/lang.rs"
            || unix == "crates/dendra-core/src/lang/tests.rs"
        {
            continue;
        }
        let src = std::fs::read_to_string(f).unwrap();
        rust_keys(&src, &name, &mut rust, &mut bad);
    }
    let page = r
        .join("crates")
        .join("dendra-daemon")
        .join("src")
        .join("web")
        .join("page");
    let mut web = BTreeMap::new();
    let mut pf = Vec::new();
    walk(&page, &["js", "html"], &mut pf);
    for f in &pf {
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        let src = std::fs::read_to_string(f).unwrap();
        if name.ends_with(".html") {
            html_keys(&src, &name, &mut web);
        } else {
            js_keys(&src, &name, &mut web, &mut bad);
        }
    }
    Sources { rust, web, bad }
}

fn hangul(s: &str) -> bool {
    s.chars()
        .any(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c) || ('\u{3131}'..='\u{318E}').contains(&c))
}

const HANGUL_OK: [&str; 1] = ["한국어"];

#[test]
fn 영어_표가_코드의_원문을_모두_덮는다() {
    let src = sources();
    assert!(src.bad.is_empty(), "원문을 읽지 못한 자리: {:#?}", src.bad);
    let mut tables: BTreeMap<&str, BTreeMap<&str, &str>> = BTreeMap::new();
    let mut all: BTreeMap<&str, (&str, &str)> = BTreeMap::new();
    let mut conflicts = Vec::new();
    for (name, body) in EN_TABLES {
        let rows = parse_table(body).unwrap_or_else(|e| panic!("lang/en/{name}.json: {e}"));
        let mut m = BTreeMap::new();
        for (k, v) in rows {
            m.insert(k, v);
            if let Some((other, ov)) = all.insert(k, (name, v))
                && ov != v
            {
                conflicts.push(format!("{k:?}: {other} {ov:?} / {name} {v:?}"));
            }
        }
        tables.insert(name, m);
    }
    assert!(conflicts.is_empty(), "표마다 번역이 다르다: {conflicts:#?}");

    let mut missing = Vec::new();
    let mut holes = Vec::new();
    for (k, at) in &src.rust {
        match all.get(k.as_str()) {
            None => missing.push(format!("{at}: {k:?}")),
            Some((_, v)) => {
                let (mut a, mut b) = (placeholders(k), placeholders(v));
                a.sort();
                b.sort();
                if a != b {
                    holes.push(format!("{at}: {k:?} → {v:?}"));
                }
            }
        }
    }
    let web = &tables["web"];
    for (k, at) in &src.web {
        match web.get(k.as_str()) {
            None => missing.push(format!("{at}: {k:?} (web.json)")),
            Some(v) => {
                let (mut a, mut b) = (placeholders(k), placeholders(v));
                a.sort();
                b.sort();
                if a != b {
                    holes.push(format!("{at}: {k:?} → {v:?}"));
                }
            }
        }
    }
    assert!(
        missing.is_empty(),
        "영어 표에 없는 원문 {}개: {missing:#?}",
        missing.len()
    );
    assert!(holes.is_empty(), "자리 표시가 다르다: {holes:#?}");

    let used: BTreeSet<&str> = src
        .rust
        .keys()
        .chain(src.web.keys())
        .map(String::as_str)
        .collect();
    let unused: Vec<String> = tables
        .iter()
        .flat_map(|(n, m)| m.keys().map(move |k| (n, k)))
        .filter(|(_, k)| !used.contains(*k))
        .map(|(n, k)| format!("{n}: {k:?}"))
        .collect();
    assert!(
        unused.is_empty(),
        "쓰이지 않는 표 줄 {}개: {unused:#?}",
        unused.len()
    );

    let left: Vec<String> = all
        .iter()
        .filter(|(_, (_, v))| {
            let mut v = v.to_string();
            for ok in HANGUL_OK {
                v = v.replace(ok, "");
            }
            hangul(&v)
        })
        .map(|(k, (n, v))| format!("{n}: {k:?} → {v:?}"))
        .collect();
    assert!(left.is_empty(), "영어 글에 한글: {left:#?}");
}

#[test]
fn 소스_읽기가_주석과_문자열을_건너뛴다() {
    let src = r##"
// t!("주석 안")
/* t!("막힌 주석") /* 겹친 */ t!("아직 주석") */
let a = "t!(\"문자열 안\")";
let b = t!("하나");
let c = t!(
    "둘 {n}",
    n = 1
);
let d = t_in!(lang::repo(&p, (1, 2)), "셋");
let e = t!(r#"넷 "따옴표""#);
let f = t!("다섯\
            이어진 줄");
let g = 't';
let h = 'x'; t!("여섯")
const K: &str = ko!("일곱");
"##;
    let mut keys = BTreeMap::new();
    let mut bad = Vec::new();
    rust_keys(src, "x.rs", &mut keys, &mut bad);
    let got: Vec<&str> = keys.keys().map(String::as_str).collect();
    assert_eq!(
        got,
        [
            "넷 \"따옴표\"",
            "다섯이어진 줄",
            "둘 {n}",
            "셋",
            "여섯",
            "일곱",
            "하나"
        ]
    );
    assert!(bad.is_empty(), "{bad:?}");

    let js = "x = t('가 {n}', {n: 1}) + t(\"나\\'s\");\n// t('주석')\nobj.t('아님'); at('아님');\n";
    let mut keys = BTreeMap::new();
    js_keys(js, "x.js", &mut keys, &mut bad);
    let got: Vec<&str> = keys.keys().map(String::as_str).collect();
    assert_eq!(got, ["가 {n}", "나's"]);
}

#[test]
fn 조사를_값의_끝소리에_맞춘다() {
    let f = |v: &str, m: &str| super::fill_shown(&format!("{{v}}{m}"), &[("v", &v)]);
    for (v, m, want) in [
        ("카드 013", "은(는)", "카드 013은"),
        ("009", "은(는)", "009는"),
        ("010", "은(는)", "010은"),
        ("체크", "은(는)", "체크는"),
        ("고치기", "을(를)", "고치기를"),
        ("조건", "이(가)", "조건이"),
        ("완료", "(으)로", "완료로"),
        ("서울", "(으)로", "서울로"),
        ("7", "(으)로", "7로"),
        ("진행", "(으)로", "진행으로"),
        ("Claude", "은(는)", "Claude는"),
        ("Kim", "을(를)", "Kim을"),
        ("URL", "(으)로", "URL로"),
        ("Young", "이(가)", "Young이"),
        ("민지", "과(와)", "민지와"),
        ("★", "은(는)", "★은(는)"),
    ] {
        assert_eq!(f(v, m), want, "{v} {m}");
    }
    assert_eq!(
        super::fill_shown("'{v}'(으)로 옮기기", &[("v", &"검토")]),
        "'검토'로 옮기기"
    );
    assert_eq!(
        super::fill_shown("`{v}`(이)라고", &[("v", &"줄")]),
        "`줄`이라고"
    );
    assert_eq!(super::fill("{v}을(를)", &[("v", &"줄")]), "줄을(를)");
}

#[test]
fn 세_친구의_이름을_서로_바꿔_옮기지_않는다() {
    let names = [("몽글", "Pip"), ("폴폴", "Dusty"), ("두리", "Tuft")];
    let mut bad = Vec::new();
    for (table, body) in EN_TABLES {
        for (k, v) in parse_table(body).unwrap() {
            let said: Vec<_> = names.iter().filter(|n| k.contains(n.0)).collect();
            if said.is_empty() {
                continue;
            }
            for (ko, en) in names {
                if v.contains(en) && !k.contains(ko) {
                    bad.push(format!("{table}: {k} → {v}"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
