use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::Path;

const MAX_FILE: u64 = 64 * 1024 * 1024;
const MAX_TEXT: usize = 20_000;
const MAX_TOTAL: usize = 400_000;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TurnText {
    pub turn_id: i64,
    pub text: String,
}

fn all_lines(
    dir: &Path,
    sessions: &[String],
    want: &HashMap<String, i64>,
) -> Vec<(i64, serde_json::Value)> {
    sessions.iter().flat_map(|s| lines(dir, s, want)).collect()
}

fn lines(
    dir: &Path,
    session_id: &str,
    want: &HashMap<String, i64>,
) -> Vec<(i64, serde_json::Value)> {
    if session_id.is_empty()
        || session_id.len() > 100
        || !session_id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    {
        return Vec::new();
    }
    let path = dir.join(format!("{session_id}.jsonl"));
    let Ok(meta) = std::fs::metadata(&path) else {
        return Vec::new();
    };
    if !meta.is_file() || meta.len() > MAX_FILE {
        return Vec::new();
    }
    let Ok(f) = std::fs::File::open(&path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in BufReader::new(f).lines() {
        let Ok(line) = line else { break };
        if !line.contains("\"assistant\"") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        let Some(turn) = v
            .get("uuid")
            .and_then(serde_json::Value::as_str)
            .and_then(|u| want.get(u))
        else {
            continue;
        };
        if v.get("type").and_then(serde_json::Value::as_str) != Some("assistant") {
            continue;
        }
        out.push((*turn, v));
    }
    out
}

pub fn collect(dir: &Path, sessions: &[String], want: &HashMap<String, i64>) -> Vec<TurnText> {
    let mut out: Vec<TurnText> = all_lines(dir, sessions, want)
        .into_iter()
        .filter_map(|(turn_id, v)| {
            let text = text_of(&v);
            (!text.trim().is_empty()).then(|| TurnText {
                turn_id,
                text: cut(&text, MAX_TEXT),
            })
        })
        .collect();
    let mut total: usize = out.iter().map(|t| t.text.chars().count()).sum();
    let mut skip = 0;
    while total > MAX_TOTAL && skip < out.len() {
        total -= out[skip].text.chars().count();
        skip += 1;
    }
    out.split_off(skip)
}

pub fn tool_turns(dir: &Path, sessions: &[String], want: &HashMap<String, i64>) -> Vec<i64> {
    let mut out: Vec<i64> = all_lines(dir, sessions, want)
        .into_iter()
        .filter(|(_, v)| {
            v.pointer("/message/content")
                .and_then(serde_json::Value::as_array)
                .is_some_and(|c| {
                    c.iter().any(|c| {
                        c.get("type").and_then(serde_json::Value::as_str) == Some("tool_use")
                    })
                })
        })
        .map(|(turn, _)| turn)
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

fn text_of(v: &serde_json::Value) -> String {
    dendra_core::paths::without_claude_paths(&raw_text_of(v))
}

fn raw_text_of(v: &serde_json::Value) -> String {
    let Some(content) = v.pointer("/message/content") else {
        return String::new();
    };
    if let Some(s) = content.as_str() {
        return s.to_string();
    }
    content
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c.get("type").and_then(serde_json::Value::as_str) == Some("text"))
        .filter_map(|c| c.get("text").and_then(serde_json::Value::as_str))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn cut(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_string();
    }
    let mut t: String = s.chars().take(n).collect();
    t.push('…');
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let d = std::env::temp_dir().join(format!(
            "dendra 시험 대화 기록 {name} {}-{n}",
            std::process::id()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn 이_노드의_턴마다_글_메시지만_모은다() {
        let dir = temp("모으기");
        let lines = [
            r#"{"type":"user","uuid":"u0","message":{"content":"해 주세요"}}"#,
            r#"{"type":"assistant","uuid":"a1","message":{"content":[{"type":"thinking","thinking":"생각"}]}}"#,
            r#"{"type":"assistant","uuid":"a2","message":{"content":[{"type":"text","text":"초안 **하나**"}]}}"#,
            r#"{"type":"assistant","uuid":"a3","message":{"content":[{"type":"tool_use","name":"Write","input":{}}]}}"#,
            r#"{"type":"assistant","uuid":"zz","message":{"content":[{"type":"text","text":"부모 쪽 대화"}]}}"#,
            "이건 JSON이 아니다 \"assistant\"",
            r#"{"type":"assistant","uuid":"a4","message":{"content":[{"type":"text","text":"저장했습니다"}]}}"#,
            r#"{"type":"assistant","uuid":"b1","message":{"content":[{"type":"text","text":"둘째 턴"}]}}"#,
        ];
        std::fs::write(dir.join("s-1.jsonl"), lines.join("\n")).unwrap();
        let want: HashMap<String, i64> = [("a1", 1), ("a2", 1), ("a3", 1), ("a4", 1), ("b1", 2)]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        let one = |s: &str| [s.to_string()];
        assert_eq!(tool_turns(&dir, &one("s-1"), &want), vec![1]);
        let got = collect(&dir, &one("s-1"), &want);
        assert_eq!(
            got,
            vec![
                TurnText {
                    turn_id: 1,
                    text: "초안 **하나**".into()
                },
                TurnText {
                    turn_id: 1,
                    text: "저장했습니다".into()
                },
                TurnText {
                    turn_id: 2,
                    text: "둘째 턴".into()
                },
            ]
        );
        assert!(collect(&dir, &one(r"..\s-1"), &want).is_empty());
        assert!(collect(&dir, &one("없음"), &want).is_empty());
        assert!(collect(&dir, &one("s-2"), &want).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
