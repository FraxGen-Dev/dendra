use std::path::Path;

use dendra_core::paths::final_path;
use dendra_core::store::Store;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::session::Sessions;

const PREFIX: &str = "always_allow:";
const MOST: usize = 100;
const LONGEST: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub service: String,
    pub tool: String,
    pub command: String,
}

pub(crate) fn simple(tool: &str, input: &Value) -> Option<String> {
    if !matches!(tool, "Bash" | "PowerShell") {
        return None;
    }
    let fields = input.as_object()?;
    if fields
        .keys()
        .any(|k| !["command", "description", "timeout"].contains(&k.as_str()))
    {
        return None;
    }
    let command = fields.get("command")?.as_str()?;
    if command.trim() != command || command.is_empty() || command.chars().count() > LONGEST {
        return None;
    }
    if command.chars().any(|c| {
        c.is_control()
            || ";&|<>`$%(){}".contains(c)
            || matches!(c, '\u{2013}'..='\u{2015}' | '\u{2018}'..='\u{201f}' | '\u{2028}' | '\u{2029}')
    }) {
        return None;
    }
    let first = command.split_whitespace().next()?;
    if first.contains('=') || first == "." {
        return None;
    }
    let said = fields.get("description").and_then(Value::as_str);
    if warned(command) || said.is_some_and(warned) {
        return None;
    }
    let words = command
        .split(|c: char| c.is_whitespace() || "\"'\\/=,:".contains(c))
        .map(|w| {
            let w = w.to_lowercase();
            [".exe", ".cmd", ".bat", ".ps1", ".com"]
                .iter()
                .find_map(|e| w.strip_suffix(e).map(String::from))
                .unwrap_or(w)
        });
    for w in words {
        if NOT_SIMPLE.contains(&w.as_str()) {
            return None;
        }
    }
    let mut parts = command.split_whitespace();
    let program = parts
        .next()?
        .trim_matches(['"', '\''])
        .rsplit(['\\', '/'])
        .next()?
        .to_lowercase();
    let program = [".exe", ".cmd", ".bat"]
        .iter()
        .find_map(|e| program.strip_suffix(e))
        .unwrap_or(&program);
    let next = parts.next();
    if RUNNERS.iter().any(|r| {
        program
            .strip_prefix(r)
            .is_some_and(|v| v.chars().all(|c| c.is_ascii_digit() || c == '.'))
    }) && next.is_none_or(|a| a.starts_with(['-', '"', '\'']) && !["-m", "--test"].contains(&a))
    {
        return None;
    }
    if next.is_none() && ["yarn", "pnpm", "bun", "deno"].contains(&program) {
        return None;
    }
    Some(command.to_string())
}

const RUNNERS: &[&str] = &[
    "node", "python", "py", "php", "ruby", "perl", "lua", "rscript",
];

const NOT_SIMPLE: &[&str] = &[
    "git",
    "dndr",
    "gh",
    "rm",
    "rmdir",
    "rd",
    "del",
    "erase",
    "ri",
    "remove-item",
    "rni",
    "move-item",
    "mv",
    "move",
    "mi",
    "ren",
    "rename-item",
    "clear-content",
    "clc",
    "set-content",
    "sc",
    "add-content",
    "ac",
    "out-file",
    "copy",
    "cp",
    "copy-item",
    "cpi",
    "new-item",
    "ni",
    "mkdir",
    "curl",
    "wget",
    "iwr",
    "irm",
    "invoke-webrequest",
    "invoke-restmethod",
    "ssh",
    "scp",
    "sftp",
    "ftp",
    "publish",
    "push",
    "deploy",
    "send",
    "mail",
    "pay",
    "purchase",
    "invoice",
    "delete",
    "drop",
    "install",
    "add",
    "npx",
    "ci",
    "i",
    "uninstall",
    "update",
    "upgrade",
    "download",
    "exec",
    "dlx",
    "bunx",
    "uvx",
    "xargs",
    "eval",
    "source",
    "env",
    "sudo",
    "su",
    "doas",
    "tee",
    "truncate",
    "dd",
    "ln",
    "chmod",
    "chown",
    "nc",
    "ncat",
    "telnet",
    "rsync",
    "bitsadmin",
    "certutil",
    "mshta",
    "rundll32",
    "regsvr32",
    "wscript",
    "cscript",
    "msiexec",
    "docker",
    "podman",
    "kubectl",
    "helm",
    "terraform",
    "pulumi",
    "ansible-playbook",
    "aws",
    "gcloud",
    "az",
    "firebase",
    "vercel",
    "netlify",
    "wrangler",
    "fastlane",
    "release",
    "upload",
    "migrate",
    "cmd",
    "powershell",
    "pwsh",
    "bash",
    "sh",
    "wsl",
    "iex",
    "invoke-expression",
    "invoke-command",
    "icm",
    "invoke-item",
    "ii",
    "start",
    "start-process",
    "saps",
    "runas",
    "reg",
    "schtasks",
    "setx",
    "format",
    "shutdown",
    "taskkill",
    "stop-process",
    "kill",
    "spps",
    "icacls",
    "takeown",
    "attrib",
    "-c",
    "-e",
    "-command",
    "-encodedcommand",
    "-enc",
    "--eval",
    "--print",
];

fn warned(text: &str) -> bool {
    const KOREAN: [&str; 6] = ["배포", "보내", "지우", "삭제", "결제", "송금"];
    const WORDS: [&str; 12] = [
        "push", "publish", "deploy", "rm", "rmdir", "del", "delete", "send", "mail", "pay",
        "purchase", "invoice",
    ];
    KOREAN.iter().any(|k| text.contains(k))
        || text.to_lowercase().contains("remove-item")
        || text
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .map(str::to_lowercase)
            .any(|w| WORDS.contains(&w.as_str()) || w == "drop")
}

pub(crate) fn may_offer(asks: bool, by_person: bool, unattended: bool, low: bool) -> bool {
    asks && by_person && !unattended && low
}

fn shell_rule(rule: &str) -> bool {
    let tool = rule.split('(').next().unwrap_or_default().trim();
    tool.starts_with('*') || ["Bash", "PowerShell"].contains(&tool)
}

pub(crate) fn service_of(sessions: &Sessions, node: i64, cwd: &Path) -> Option<String> {
    let repo = sessions.knowledge_repo().ok().flatten()?;
    if dendra_core::reading::company_rule(&repo, false, shell_rule)
        || crate::cards::reviews_any(sessions, node) != Ok(false)
    {
        return None;
    }
    let cwd = final_path(cwd).ok()?;
    let records = sessions.store().worktrees().ok()?;
    let rec = records
        .iter()
        .find(|r| final_path(Path::new(&r.path)).is_ok_and(|p| p == cwd))?;
    let (works, _) = crate::cards::roles_of(sessions, node);
    let same = works.iter().any(|(n, _)| {
        crate::cards::card(sessions, *n).is_ok_and(|c| {
            c.node_id == Some(rec.node_id) && c.service.as_deref() == Some(rec.service.as_str())
        })
    });
    same.then(|| rec.service.clone())
}

fn read(store: &Store, service: &str) -> Vec<(String, String)> {
    store
        .setting(&format!("{PREFIX}{service}"))
        .ok()
        .flatten()
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default()
}

fn write(store: &Store, service: &str, list: &[(String, String)]) -> Result<(), String> {
    let text = serde_json::to_string(list).map_err(|e| e.to_string())?;
    store.set_setting(&format!("{PREFIX}{service}"), &text)
}

pub(crate) fn allowed(store: &Store, service: &str, tool: &str, command: &str) -> bool {
    read(store, service)
        .iter()
        .any(|(t, c)| t == tool && c == command)
}

pub(crate) fn add(store: &Store, service: &str, tool: &str, command: &str) -> Result<(), String> {
    let mut list = read(store, service);
    if list.iter().any(|(t, c)| t == tool && c == command) {
        return Ok(());
    }
    list.push((tool.into(), command.into()));
    let extra = list.len().saturating_sub(MOST);
    list.drain(..extra);
    write(store, service, &list)
}

pub(crate) fn list(store: &Store) -> Result<Vec<Saved>, String> {
    let mut out = Vec::new();
    for key in store.setting_keys(PREFIX)? {
        let service = key[PREFIX.len()..].to_string();
        out.extend(
            read(store, &service)
                .into_iter()
                .map(|(tool, command)| Saved {
                    service: service.clone(),
                    tool,
                    command,
                }),
        );
    }
    Ok(out)
}

pub(crate) fn remove(store: &Store, which: &Saved) -> Result<(), String> {
    let mut list = read(store, &which.service);
    list.retain(|(t, c)| !(t == &which.tool && c == &which.command));
    write(store, &which.service, &list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ok(command: &str) -> bool {
        simple("PowerShell", &json!({ "command": command })).is_some()
    }

    #[test]
    fn 간단한_명령_하나만_받는다() {
        for yes in [
            "npm test",
            "cargo test -p shop",
            "node test/level.test.js",
            "python -m pytest tests",
            r"python 도구\확인.py 자료.csv",
            "npm run build",
            "node --test",
            "python3 a.py",
            "yarn test",
        ] {
            assert!(ok(yes), "{yes}");
        }
        for no in [
            "",
            " npm test",
            "npm test; rm x",
            "npm test && git commit -m x",
            "npm test | clip",
            "npm test > out.txt",
            "npm test\nrm x",
            "echo `whoami`",
            "echo $(whoami)",
            "echo $env:USERPROFILE",
            "echo %USERPROFILE%",
            "A=1 npm test",
            "echo (rm x)",
            "& npm test",
            ". .\\x.ps1",
            "git status",
            "GIT.EXE status",
            r"C:\tools\git.exe status",
            "\"git\" status",
            "dndr card save x",
            "rm -rf build",
            "del a.txt",
            "Remove-Item a",
            "npm publish",
            "npm install",
            "curl http://x",
            "python -c print",
            "node -e x",
            "cmd /c dir",
            "powershell -File x.ps1",
            "node deploy.js",
            "npm run 배포",
            "npm run send-mail",
            "npm ci",
            "yarn",
            "node",
            "node -p x",
            "python3.12 -",
            "php -r x",
            r"C:\\py\\Python.exe -ic x",
            "terraform apply",
            "npm run release",
        ] {
            assert!(!ok(no), "{no}");
        }
        assert!(!ok(&"a ".repeat(200)));
        assert!(simple("Write", &json!({"command": "npm test"})).is_none());
        assert!(
            simple(
                "Bash",
                &json!({"command": "npm test", "run_in_background": true})
            )
            .is_none()
        );
        assert!(
            simple(
                "Bash",
                &json!({"command": "npm test", "dangerouslyDisableSandbox": true})
            )
            .is_none()
        );
        assert!(
            simple(
                "Bash",
                &json!({"command": "npm run x", "description": "Deploy the site"})
            )
            .is_none()
        );
        assert!(
            simple(
                "Bash",
                &json!({"command": "npm test", "description": "Run tests", "timeout": 1000})
            )
            .is_some()
        );
    }

    #[test]
    fn 사람이_시작한_낮은_수준의_턴만() {
        assert!(may_offer(true, true, false, true));
        for (asks, by_person, unattended, low) in [
            (false, true, false, true),
            (true, false, false, true),
            (true, true, true, true),
            (true, true, false, false),
        ] {
            assert!(!may_offer(asks, by_person, unattended, low));
        }
    }

    #[test]
    fn 저장과_지우기는_서비스마다_글이_똑같을_때만() {
        let store = Store::open_in_memory().unwrap();
        add(&store, "가게", "PowerShell", "npm test").unwrap();
        add(&store, "가게", "PowerShell", "npm test").unwrap();
        assert!(allowed(&store, "가게", "PowerShell", "npm test"));
        for (s, t, c) in [
            ("다른", "PowerShell", "npm test"),
            ("가게", "Bash", "npm test"),
            ("가게", "PowerShell", "npm test "),
            ("가게", "PowerShell", "npm tes"),
        ] {
            assert!(!allowed(&store, s, t, c), "{s} {t} {c}");
        }
        let all = list(&store).unwrap();
        assert_eq!(all.len(), 1);
        remove(&store, &all[0]).unwrap();
        assert!(list(&store).unwrap().is_empty());
    }
}
