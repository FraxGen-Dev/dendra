use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::{Value, json};

use crate::lang::Lang;
use crate::t_in;

pub const ARG: &str = "__finish-answer";
const TIMEOUT_SECS: u64 = 5;
const TOOLS_MIN: usize = 5;
const SHORT_MAX: usize = 300;
const HOLLOW_MAX: usize = 120;
const INPUT_MAX: u64 = 4 * 1024 * 1024;
const TAIL_MAX: u64 = 8 * 1024 * 1024;

pub fn group(dndr: &Path, l: Lang) -> Value {
    let lang = match l {
        Lang::En => "en",
        Lang::Ko => "ko",
    };
    json!({"hooks": [{
        "type": "command",
        "command": dndr.to_string_lossy(),
        "args": [ARG, lang],
        "timeout": TIMEOUT_SECS,
    }]})
}

pub fn add(settings: &mut Value, dndr: &Path, l: Lang) {
    let Some(obj) = settings.as_object_mut() else {
        return;
    };
    let hooks = obj.entry("hooks").or_insert_with(|| json!({}));
    if let Some(list) = hooks
        .as_object_mut()
        .map(|h| h.entry("Stop").or_insert_with(|| json!([])))
        .and_then(Value::as_array_mut)
    {
        list.push(group(dndr, l));
    }
}

pub fn main(args: &[std::ffi::OsString]) {
    let l = match args.first() {
        Some(a) if a == "en" => Lang::En,
        _ => Lang::Ko,
    };
    let mut text = String::new();
    if std::io::stdin()
        .take(INPUT_MAX)
        .read_to_string(&mut text)
        .is_err()
    {
        return;
    }
    if let Some(out) = answer(&text, l) {
        println!("{out}");
    }
}

fn answer(text: &str, l: Lang) -> Option<String> {
    let v: Value = serde_json::from_str(text).ok()?;
    if v["hook_event_name"] != "Stop" || v["stop_hook_active"] != false {
        return None;
    }
    if v["background_tasks"]
        .as_array()
        .is_some_and(|t| !t.is_empty())
    {
        return None;
    }
    let last = v["last_assistant_message"].as_str()?;
    let hollow = hollow(last);
    if !hollow && !unfinished(last) {
        return None;
    }
    let path = Path::new(v["transcript_path"].as_str()?);
    let id = v["session_id"].as_str().filter(|s| !s.is_empty())?;
    if path.file_name()? != format!("{id}.jsonl").as_str() || !path.metadata().ok()?.is_file() {
        return None;
    }
    let turn = Turn::read(&tail(path)?);
    let go = if hollow {
        turn.said <= HOLLOW_MAX
    } else {
        turn.tools >= TOOLS_MIN && !turn.marked
    };
    go.then(|| json!({"decision": "block", "reason": reason(l)}).to_string())
}

fn reason(l: Lang) -> &'static str {
    t_in!(
        l,
        "답이 결과를 적기 전에 끝났다. 한 일을 다시 하거나 새 일을 시작하지 말고, 이미 알아낸 결과를 처음 답하듯 빠짐없이 적는다. 사람의 답이 있어야 이어 갈 수 있으면 그것을 묻는다."
    )
}

fn unfinished(last: &str) -> bool {
    let s = last.trim();
    if s.is_empty() || s.chars().count() > SHORT_MAX || marked(s) || s.contains("```") {
        return false;
    }
    let end = s.lines().last().unwrap_or_default();
    let end = end.trim_end_matches(['"', '\'', ')', ']', '*', '.', '!', ' ']);
    !end.ends_with(['?', '？'])
        && ![
            "주세요",
            "주십시오",
            "주시겠어요",
            "please",
            "Please",
            "let me know",
            "Let me know",
        ]
        .iter()
        .any(|w| end.contains(w))
}

fn hollow(last: &str) -> bool {
    let body = shown(last);
    [
        "결과가 괜찮으면 이 답 아래에서",
        "If the result is good, you can finish it below this answer",
    ]
    .iter()
    .any(|w| body.starts_with(w))
        && body.lines().count() == 1
        && body.chars().count() <= HOLLOW_MAX
}

fn shown(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some((a, b)) = rest.split_once("<!--") {
        out += a;
        rest = b.split_once("-->").map_or("", |x| x.1);
    }
    out += rest;
    out.trim().to_string()
}

fn marked(s: &str) -> bool {
    s.contains("```send")
        || s.split("<!--").skip(1).any(|c| {
            let c = c.trim_start();
            ["result", "ask", "no-role", "done", "needs-run"]
                .iter()
                .any(|m| c.starts_with(m))
        })
}

pub fn tail(path: &Path) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(TAIL_MAX))).ok()?;
    let mut b = Vec::new();
    f.take(TAIL_MAX).read_to_end(&mut b).ok()?;
    Some(String::from_utf8_lossy(&b).into_owned())
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Turn {
    tools: usize,
    marked: bool,
    said: usize,
}

impl Turn {
    fn read(text: &str) -> Turn {
        let mut t = Turn::default();
        for line in text.lines().rev() {
            let Ok(v) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            if v["isSidechain"] == true {
                continue;
            }
            let content = &v["message"]["content"];
            let blocks = content.as_array().map(Vec::as_slice).unwrap_or_default();
            match v["type"].as_str() {
                Some("assistant") => {
                    for b in blocks {
                        match b["type"].as_str() {
                            Some("tool_use") => t.tools += 1,
                            Some("text") => {
                                let s = b["text"].as_str().unwrap_or_default();
                                t.marked |= marked(s);
                                t.said = t.said.max(shown(s).chars().count());
                            }
                            _ => {}
                        }
                    }
                }
                Some("user")
                    if v["isMeta"] != true
                        && !blocks.iter().any(|b| b["type"] == "tool_result") =>
                {
                    break;
                }
                _ => {}
            }
        }
        t
    }
}

#[cfg(test)]
#[path = "finish_hook_tests.rs"]
mod tests;
