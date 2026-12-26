use std::io::Read;
use std::path::{Path, PathBuf};

use dendra_core::paths;
use dendra_core::reading::{Scope, open_file};
use dendra_core::t;
use serde::Serialize;

use crate::session::Sessions;

const MAX: usize = 32 * 1024;
const MAX_FILES: usize = 3;

const EXT: [&str; 11] = [
    ".js", ".mjs", ".cjs", ".ts", ".py", ".sh", ".ps1", ".bat", ".cmd", ".rb", ".pl",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Script {
    pub name: String,
    pub text: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct Seen {
    path: PathBuf,
    pub(crate) script: Script,
}

pub(crate) fn peek(
    sessions: &Sessions,
    node: i64,
    tool: &str,
    input: &serde_json::Value,
    cwd: &Path,
    turn: &[String],
) -> Vec<Seen> {
    if !matches!(tool, "Bash" | "PowerShell") {
        return Vec::new();
    }
    let Some(command) = input.get("command").and_then(serde_json::Value::as_str) else {
        return Vec::new();
    };
    let named = candidates(command);
    if named.is_empty() {
        return Vec::new();
    }
    let Ok(work) = paths::final_path(cwd) else {
        return Vec::new();
    };
    let at = |p: &str| paths::final_path(&cwd.join(p)).ok();
    let written: Vec<PathBuf> = {
        let mut all: Vec<String> = turn.to_vec();
        let st = sessions.store();
        if let Ok((rows, _)) = st.ledger_list(Some(node), None) {
            for r in rows.iter().filter(|r| r.files > 0) {
                if let Ok(Some(e)) = st.ledger_entry(r.id) {
                    all.extend(e.files.into_iter().filter(|f| f.tool).map(|f| f.path));
                }
            }
        }
        all.iter().filter_map(|p| at(p)).collect()
    };
    let scope = Scope {
        work: Some(work),
        ..Scope::default()
    };
    let mut out: Vec<Seen> = Vec::new();
    for name in named {
        let Ok(real) = scope.check(&name, cwd) else {
            continue;
        };
        if !written.contains(&real) || out.iter().any(|s| s.path == real) {
            continue;
        }
        let (text, note) = read(&real);
        out.push(Seen {
            path: real,
            script: Script { name, text, note },
        });
        if out.len() == MAX_FILES {
            break;
        }
    }
    out
}

pub(crate) fn changed(seen: &mut [Seen]) -> bool {
    let mut any = false;
    for s in seen {
        let now = paths::final_path(&s.path)
            .ok()
            .filter(|p| *p == s.path)
            .map(|p| read(&p))
            .unwrap_or_else(|| (None, Some(t!("이제 읽을 수 없습니다.").into())));
        if now != (s.script.text.clone(), s.script.note.clone()) {
            (s.script.text, s.script.note) = now;
            any = true;
        }
    }
    any
}

fn read(path: &Path) -> (Option<String>, Option<String>) {
    let no = |why: &str| (None, Some(why.to_string()));
    let Ok((file, _, links)) = open_file(path) else {
        return no(t!("이제 읽을 수 없습니다."));
    };
    if links != 1 {
        return no(t!("다른 이름이 있는 파일이라 보이지 않습니다."));
    }
    let mut bytes = Vec::new();
    if file.take(MAX as u64 + 1).read_to_end(&mut bytes).is_err() {
        return no(t!("이제 읽을 수 없습니다."));
    }
    if bytes.len() > MAX {
        return no(t!("너무 커서 보이지 않습니다. 파일을 직접 열어 보십시오."));
    }
    match String::from_utf8(bytes) {
        Ok(s) => (Some(s), None),
        Err(_) => no(t!("글이 아니라 보이지 않습니다.")),
    }
}

fn candidates(command: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    for c in command.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => word.push(c),
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c.is_whitespace() || ";|&()<>=".contains(c) => {
                words.push(std::mem::take(&mut word));
            }
            None => word.push(c),
        }
    }
    words.push(word);
    words.retain(|w| {
        let l = w.to_ascii_lowercase();
        !w.starts_with('-') && EXT.iter().any(|e| l.len() > e.len() && l.ends_with(e))
    });
    words
}

#[cfg(test)]
mod tests {
    use super::candidates;

    #[test]
    fn scripts_are_found_in_a_command_line() {
        assert_eq!(candidates("node _shot.mjs"), ["_shot.mjs"]);
        assert_eq!(
            candidates(
                "cd a && python \"내 폴더\\run me.py\" --out=x.sh; powershell -File .\\a.ps1"
            ),
            ["내 폴더\\run me.py", "x.sh", ".\\a.ps1"]
        );
        assert!(candidates("git status; echo hi").is_empty());
    }
}
