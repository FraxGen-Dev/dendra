pub mod answers;
pub mod chain;
pub mod fill;
pub mod flow;
pub mod qbox;
pub mod repo;
pub mod spec;
pub mod web;

mod skeleton {
    include!(concat!(env!("OUT_DIR"), "/skeleton.rs"));
}

pub use skeleton::HASH as SKELETON_HASH;

use dendra_core::lang::Lang;

pub fn skeleton_file(lang: Lang, rel: &str) -> Option<&'static [u8]> {
    skeleton_files(lang)
        .find(|(p, _)| *p == rel)
        .map(|(_, b)| b)
}

pub fn skeleton_files(lang: Lang) -> impl Iterator<Item = (&'static str, &'static [u8])> {
    let prefix = lang.code();
    skeleton::FILES.iter().filter_map(move |(p, b)| {
        p.strip_prefix(prefix)
            .and_then(|r| r.strip_prefix('/'))
            .map(|r| (r, *b))
    })
}

pub fn skeleton_all() -> &'static [(&'static str, &'static [u8])] {
    skeleton::FILES
}

pub fn spec_in(lang: Lang) -> Result<spec::Spec, String> {
    let bytes = skeleton_file(lang, "onboarding/questions.json").ok_or_else(|| {
        dendra_core::t!("실행 파일에 질문 목록(onboarding/questions.json)이 없습니다.").to_string()
    })?;
    serde_json::from_slice(bytes)
        .map_err(|e| dendra_core::t!("질문 목록을 읽을 수 없습니다: {e}", e = e))
}

pub fn spec() -> Result<spec::Spec, String> {
    spec_in(dendra_core::lang::ui())
}

pub fn spec_static_in(lang: Lang) -> Result<&'static spec::Spec, String> {
    static EN: std::sync::OnceLock<Result<spec::Spec, String>> = std::sync::OnceLock::new();
    static KO: std::sync::OnceLock<Result<spec::Spec, String>> = std::sync::OnceLock::new();
    let cell = match lang {
        Lang::En => &EN,
        Lang::Ko => &KO,
    };
    cell.get_or_init(|| spec_in(lang))
        .as_ref()
        .map_err(Clone::clone)
}

pub fn spec_static() -> Result<&'static spec::Spec, String> {
    spec_static_in(dendra_core::lang::ui())
}

pub fn spec_from(json: &str) -> Result<spec::Spec, String> {
    serde_json::from_str(json)
        .map_err(|e| dendra_core::t!("질문 목록을 읽을 수 없습니다: {e}", e = e))
}

#[cfg(test)]
mod tests {
    #[test]
    fn 실행_파일에_든_질문_목록은_공백만_빠지고_원본과_같은_값이다() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("template");
        for l in dendra_core::lang::ALL {
            let src = src.join(l.code()).join("onboarding").join("questions.json");
            let src = std::fs::read_to_string(src).unwrap();
            let embedded = super::skeleton_file(l, "onboarding/questions.json").unwrap();
            assert!(embedded.len() < src.len());
            let a: serde_json::Value = serde_json::from_str(&src).unwrap();
            let b: serde_json::Value = serde_json::from_slice(embedded).unwrap();
            assert_eq!(a, b);
            assert_eq!(super::spec_in(l).unwrap().lang(), l);
        }
    }

    #[test]
    fn 이어지는_질문의_틀이_질문_목록과_맞는다() {
        use super::spec::{ACTIONS, FACTS, Form, Trigger};
        let s = super::spec_in(dendra_core::lang::Lang::Ko).unwrap();
        assert_eq!(s.chain, "1");
        assert_eq!(
            s.first,
            [
                "company_name",
                "business_line",
                "business_kinds",
                "people_mode",
                "people.0.name"
            ]
        );
        let q = |id: &str| s.question(id).unwrap_or_else(|| panic!("{id}"));
        fn facts(t: &Trigger) -> Vec<&str> {
            match t {
                Trigger::Count((n, _)) => vec![n.as_str()],
                Trigger::Any(v) | Trigger::All(v) => v.iter().flat_map(facts).collect(),
            }
        }
        let mut asked = std::collections::BTreeSet::new();
        for st in &s.steps {
            for a in &st.ask {
                q(a);
                assert!(asked.insert(a.clone()), "{a}가 두 묶음에 있다");
            }
            for f in st.on.iter().flat_map(facts) {
                assert!(FACTS.contains(&f), "{f}");
            }
        }
        for x in &s.questions {
            if x.form == Form::Derived || s.first.contains(&x.id) || x.id == "people" {
                continue;
            }
            assert!(asked.contains(&x.id), "{}가 어느 묶음에도 없다", x.id);
        }
        for h in &s.howto {
            assert!(
                h.action.as_deref().is_none_or(|a| ACTIONS.contains(&a)),
                "{}",
                h.id
            );
            for t in &h.terms {
                assert!(s.terms.iter().any(|x| x.id == *t), "{t}");
            }
        }
        for x in &s.questions {
            if x.form == Form::Group || x.form == Form::Derived || s.first.contains(&x.id) {
                continue;
            }
            assert!(
                x.undecided.allowed
                    || !x.later.is_empty()
                    || x.derive.iter().any(|d| d.when.is_none()),
                "{}",
                x.id
            );
        }
        let all = s
            .questions
            .iter()
            .flat_map(|x| std::iter::once(x).chain(&x.fields));
        let mut sensitive = 0;
        for x in all {
            if x.sensitive.is_some() || x.no_estimate {
                sensitive += 1;
                assert!(!x.later.iter().any(|d| d.estimate), "{}", x.id);
                assert!(!x.derive.iter().any(|d| d.estimate), "{}", x.id);
            }
        }
        assert!(sensitive >= 15, "{sensitive}");
        for id in ["doc_language", "tone"] {
            assert!(q(id).later.iter().all(|d| d.estimate), "{id}");
            assert!(!q(id).later.is_empty(), "{id}");
        }
        assert_eq!(s.first_cards.len(), 38);
        let kq = q("business_kinds");
        let kinds: Vec<&str> = kq
            .options
            .iter()
            .filter(|o| !o.custom)
            .map(|o| o.id.as_str())
            .collect();
        assert_eq!(kinds.len(), 19);
        for k in &kinds {
            let n = s.first_cards.iter().filter(|c| c.kind == *k).count();
            assert_eq!(n, 2, "{k}");
        }
        let code: Vec<&str> = kq
            .options
            .iter()
            .filter(|o| o.tags.iter().any(|t| t == "code"))
            .map(|o| o.id.as_str())
            .collect();
        assert_eq!(
            code,
            ["frontend", "backend", "mobile", "infra", "data", "qa"]
        );
        let mut groups: Vec<&str> = kq.options.iter().map(|o| o.group.as_str()).collect();
        groups.dedup();
        assert_eq!(groups, ["개발", "만들기", "사업", "가게·서비스", ""]);
        assert!(kq.options.last().unwrap().custom);
        for c in &s.first_cards {
            assert!(!c.title.is_empty() && c.done.is_empty(), "{}", c.title);
            assert!(
                c.ask.as_deref().is_some_and(|a| !a.is_empty()),
                "{}",
                c.title
            );
        }
    }

    #[test]
    fn 영어_질문_목록은_한국어와_틀이_같다() {
        use dendra_core::lang::Lang;
        use serde_json::Value;
        fn hangul(s: &str) -> bool {
            s.chars().any(|c| ('\u{ac00}'..='\u{d7a3}').contains(&c))
        }
        fn slots(s: &str) -> Vec<String> {
            let mut v: Vec<String> = s
                .split('{')
                .skip(1)
                .map(|r| {
                    r.chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
                        .collect()
                })
                .filter(|n: &String| !n.is_empty())
                .collect();
            v.sort();
            v
        }
        fn same(ko: &Value, en: &Value, path: &str, out: &mut Vec<String>) {
            match (ko, en) {
                (Value::Object(a), Value::Object(b)) => {
                    let ka: Vec<_> = a.keys().collect();
                    let kb: Vec<_> = b.keys().collect();
                    if ka != kb {
                        out.push(format!("{path}: 열쇠 {ka:?} / {kb:?}"));
                        return;
                    }
                    for (k, x) in a {
                        same(x, &b[k], &format!("{path}.{k}"), out);
                    }
                }
                (Value::Array(a), Value::Array(b)) => {
                    if a.len() != b.len() {
                        out.push(format!("{path}: 길이 {} / {}", a.len(), b.len()));
                        return;
                    }
                    let id = |x: &Value| x.get("id").and_then(Value::as_str).map(str::to_string);
                    if a.iter().all(|x| id(x).is_some()) {
                        for x in a {
                            let i = id(x).unwrap();
                            match b.iter().find(|y| id(y).as_deref() == Some(&i)) {
                                Some(y) => same(x, y, &format!("{path}/{i}"), out),
                                None => out.push(format!("{path}: 영어에 {i}가 없다")),
                            }
                        }
                    } else {
                        for (i, (x, y)) in a.iter().zip(b).enumerate() {
                            same(x, y, &format!("{path}[{i}]"), out);
                        }
                    }
                }
                (Value::String(a), Value::String(b)) => {
                    if hangul(b) {
                        out.push(format!("{path}: 영어에 한글 {b}"));
                    } else if !hangul(a) {
                        if a != b {
                            out.push(format!("{path}: {a} / {b}"));
                        }
                    } else if b.is_empty() || slots(a) != slots(b) {
                        out.push(format!("{path}: 자리 {a} / {b}"));
                    }
                }
                _ => {
                    if ko != en {
                        out.push(format!("{path}: {ko} / {en}"));
                    }
                }
            }
        }
        let read = |l: Lang| -> Value {
            serde_json::from_slice(super::skeleton_file(l, "onboarding/questions.json").unwrap())
                .unwrap()
        };
        let (mut ko, mut en) = (read(Lang::Ko), read(Lang::En));
        assert_eq!(en["lang"], "en");
        assert_eq!(en["undecided"], serde_json::json!(["TBD", "later"]));
        assert_eq!(en["estimate_mark"], "(estimated)");
        let doc = |v: &mut Value| -> Value {
            let q = v["questions"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|q| q["id"] == "doc_language")
                .unwrap();
            q["later"]["choose"].take()
        };
        assert_eq!(doc(&mut ko), serde_json::json!(["ko"]));
        assert_eq!(doc(&mut en), serde_json::json!(["en"]));
        for k in ["lang", "undecided", "estimate_mark", "about"] {
            ko[k].take();
            en[k].take();
        }
        let mut out = Vec::new();
        same(&ko, &en, "", &mut out);
        assert!(out.is_empty(), "{}", out.join("\n"));
        let s = super::spec_in(Lang::En).unwrap();
        let kq = s.question("business_kinds").unwrap();
        let mut groups: Vec<&str> = kq.options.iter().map(|o| o.group.as_str()).collect();
        groups.dedup();
        assert_eq!(
            groups,
            [
                "Development",
                "Making",
                "Business",
                "Shops and services",
                ""
            ]
        );
        assert_eq!(s.lang(), Lang::En);
    }

    #[test]
    fn 질문_목록_말고는_실행_파일에_든_뼈대가_원본과_바이트까지_같다() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("template");
        let mut differ = Vec::new();
        for (rel, bytes) in super::skeleton_all() {
            let src = std::fs::read(root.join(rel)).unwrap();
            if src != *bytes {
                differ.push(*rel);
            }
        }
        assert_eq!(
            differ,
            [
                "en/onboarding/questions.json",
                "ko/onboarding/questions.json"
            ]
        );
        let build = include_str!("../../build.rs");
        assert!(build.contains("const MINIFIED: &str = \"onboarding/questions.json\";"));
        assert!(!build.contains("ends_with(\".json\")"));
    }
}
