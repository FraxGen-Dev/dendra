use std::collections::{BTreeMap, HashMap};

use dendra_core::lang::Lang;
use dendra_core::personal::company::Rule;
use dendra_core::personal::{facts, index, links};
use serde_json::Value;

pub const L: Lang = Lang::Ko;

pub fn s(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_string()
}

pub fn list(v: &Value, k: &str) -> Vec<String> {
    v[k].as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

pub fn jsonl(path: &str) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("{path}: {e}"))
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

pub fn words_file(path: &str) -> HashMap<String, Vec<String>> {
    jsonl(path)
        .iter()
        .map(|v| (s(v, "id"), list(v, "words")))
        .collect()
}

fn said(v: &Value) -> String {
    match s(v, "name") {
        n if n.is_empty() => s(v, "text"),
        n => format!("{n}: {}", s(v, "text")),
    }
}

pub fn files_of(
    items: &[Value],
    alias: &HashMap<String, Vec<String>>,
) -> (Vec<(String, String)>, Vec<Rule>) {
    let mut files: BTreeMap<String, String> = BTreeMap::new();
    let mut rules: BTreeMap<String, String> = BTreeMap::new();
    let mut by_id = HashMap::new();
    let mut sorted: Vec<&Value> = items.iter().collect();
    sorted.sort_by_key(|v| (s(v, "date"), s(v, "id")));
    for v in &sorted {
        by_id.insert(s(v, "id"), format!("{}: {}", s(v, "id"), said(v)));
    }
    let mut changes = String::from("# 바뀐 기록\n");
    for v in &sorted {
        let (id, kind, svc, date) = (s(v, "id"), s(v, "kind"), s(v, "service"), s(v, "date"));
        let line = by_id[&id].clone();
        let also = alias.get(&id).map_or_else(String::new, |w| {
            facts::also_suffix(L, &w.iter().map(String::as_str).collect::<Vec<_>>())
        });
        let mut add =
            |path: &str, text: String| files.entry(path.to_string()).or_default().push_str(&text);
        match kind.as_str() {
            "fact" => add("company/facts.md", format!("- {line}{also}\n")),
            "lesson" => add("company/tried.md", format!("- {line}{also}\n")),
            "decision" => add(
                &format!("company/decisions/{id}.md"),
                format!("# 결정\n\n- {line}\n"),
            ),
            "howto" if svc.is_empty() => add(
                &format!("skills/{id}/SKILL.md"),
                format!("---\nname: {id}\ndescription: {line}\n---\n"),
            ),
            "howto" => add(&format!("services/{svc}/{id}.md"), format!("- {line}\n")),
            "done" => add(
                &format!("board/cards/{}-x.md", &id[1..]),
                format!(
                    "# {} \n\n- 상태: 완료\n- 서비스: {svc}\n\n## 기록\n\n- {date}: 결과 한 줄: {}\n",
                    &id[1..],
                    said(v)
                ),
            ),
            _ => {
                let path = if svc.is_empty() {
                    "company/rules/work.md".to_string()
                } else {
                    format!("services/{svc}/done.md")
                };
                rules
                    .entry(path)
                    .or_default()
                    .push_str(&format!("- {line}\n"));
            }
        }
        if let Some(old) = by_id.get(&s(v, "supersedes")) {
            changes.push_str(&links::change_line(&date, old, &line, "x"));
            changes.push('\n');
        }
    }
    files.insert("company/changes.md".into(), changes);
    let rules = rules
        .into_iter()
        .map(|(path, body)| Rule {
            title: path.clone(),
            path,
            required: false,
            body,
            when: None,
        })
        .collect();
    (files.into_iter().collect(), rules)
}

#[allow(dead_code)]
pub fn id_of(line: &str) -> Option<String> {
    if let Some((_, n)) = line.rsplit_once("card ") {
        let n: u32 = n.trim_end_matches(')').parse().ok()?;
        return Some(format!("k{n:04}"));
    }
    id_in(line)
}

fn id_in(line: &str) -> Option<String> {
    line.match_indices('k').find_map(|(at, _)| {
        let rest = &line[at + 1..];
        let n = rest.bytes().take_while(u8::is_ascii_digit).count();
        (n >= 4 && rest[n..].starts_with(':')).then(|| format!("k{}", &rest[..n]))
    })
}

pub fn item_id(x: &index::Item) -> String {
    match x.card {
        Some(n) => format!("k{n:04}"),
        None => id_in(&x.text).unwrap_or_default(),
    }
}
