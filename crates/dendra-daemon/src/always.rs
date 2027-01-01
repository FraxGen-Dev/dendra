use std::collections::BTreeSet;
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
    let mut next = parts.next();
    if program.starts_with("python") && next == Some("-B") {
        next = parts.next();
    }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Keep {
    #[default]
    Once,
    Rest,
    Always,
}

impl From<bool> for Keep {
    fn from(always: bool) -> Keep {
        if always { Keep::Always } else { Keep::Once }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Said {
    yes: u32,
    no: bool,
    rest: bool,
    seen: BTreeSet<String>,
}

const TIRED: u32 = 2;

impl Said {
    pub(crate) fn answer(&mut self, allowed: bool, keep: Keep, tool: &str, input: &Value) {
        if allowed {
            self.seen.extend(programs(tool, input).unwrap_or_default());
            self.yes = self.yes.saturating_add(1);
            self.rest |= keep == Keep::Rest && !self.no;
        } else {
            self.no = true;
            self.rest = false;
        }
    }
    pub(crate) fn rest(&self, tool: &str, input: &Value) -> bool {
        self.rest && programs(tool, input).is_some_and(|p| p.iter().all(|x| self.seen.contains(x)))
    }
    pub(crate) fn tired(&self) -> bool {
        !self.no && self.yes >= TIRED
    }
}

fn programs(tool: &str, input: &Value) -> Option<BTreeSet<String>> {
    if !matches!(tool, "Bash" | "PowerShell") {
        return None;
    }
    let command = input.get("command").and_then(Value::as_str)?;
    if command.trim().is_empty() {
        return None;
    }
    let (mut parts, mut now, mut quote, mut before) = (Vec::new(), String::new(), None, '\n');
    for c in command.chars() {
        match quote {
            Some(q) => {
                if c == '`' || (q == '"' && c == '(' && now.ends_with('$')) {
                    return None;
                }
                if c == q {
                    quote = None;
                }
                now.push(c);
            }
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                now.push(c);
            }
            None if c == '`' => return None,
            None if matches!(c, '\n' | '\r' | ';' | '|' | '&' | '(' | ')' | '{' | '}') => {
                parts.push((before, std::mem::take(&mut now)));
                before = c;
            }
            None => now.push(c),
        }
    }
    if quote.is_some() {
        return None;
    }
    parts.push((before, now));
    let mut out = BTreeSet::new();
    for (before, p) in &parts {
        let mut p = p.trim();
        if tool == "PowerShell" && *before != '&' {
            while p.starts_with(['$', '['])
                && let Some((_, right)) = p.split_once('=')
            {
                p = right.trim();
            }
            if p.starts_with('$') {
                if let Some((_, name)) = p.rsplit_once('.') {
                    out.insert(format!(".{}", name.to_lowercase()));
                }
                continue;
            }
            if p.starts_with(|c: char| c.is_ascii_digit() || "\"'@,-+!".contains(c)) {
                continue;
            }
        }
        if p.is_empty() {
            continue;
        }
        let first = match p.chars().next() {
            Some(q @ ('"' | '\'')) => p[1..].split(q).next()?,
            _ => p.split_whitespace().next()?,
        };
        let name = first.rsplit(['/', '\\']).next()?.to_lowercase();
        let name = [".exe", ".cmd", ".bat", ".ps1", ".com"]
            .iter()
            .find_map(|e| name.strip_suffix(e))
            .unwrap_or(&name);
        out.insert(name.to_string());
    }
    Some(out)
}

pub(crate) fn this_turn(tool: &str, input: &Value) -> bool {
    if !matches!(tool, "Bash" | "PowerShell") {
        return false;
    }
    let Some(fields) = input.as_object() else {
        return false;
    };
    if fields
        .keys()
        .any(|k| !["command", "description", "timeout"].contains(&k.as_str()))
    {
        return false;
    }
    let Some(command) = fields.get("command").and_then(Value::as_str) else {
        return false;
    };
    let said = fields.get("description").and_then(Value::as_str);
    if command.trim().is_empty() || warned(command) || said.is_some_and(warned) {
        return false;
    }
    let low = command.to_lowercase();
    if low.contains("\\\\")
        || low.contains('`')
        || SECRET_PLACES.iter().any(|s| low.contains(s))
        || !low
            .chars()
            .all(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
    {
        return false;
    }
    let words: Vec<&str> = low
        .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-'))
        .map(|w| w.trim_start_matches('-'))
        .filter(|w| !w.is_empty())
        .collect();
    if words.iter().any(|w| ASK_STILL.contains(w)) {
        return false;
    }
    !(words.iter().any(|w| PACKAGERS.contains(w)) && words.iter().any(|w| FETCHING.contains(w)))
}

const SECRET_PLACES: &[&str] = &[
    ".env",
    ".ssh",
    ".aws",
    ".claude",
    ".codex",
    ".npmrc",
    ".netrc",
    "id_rsa",
    "id_ed25519",
    "credential",
    "password",
    "secret",
    "_account",
];

const PACKAGERS: &[&str] = &[
    "npm", "pnpm", "yarn", "bun", "deno", "pip", "pip3", "uv", "cargo", "gem", "composer",
];
const FETCHING: &[&str] = &[
    "i", "ci", "add", "update", "create", "init", "link", "sync", "x",
];

const ASK_STILL: &[&str] = &[
    "git",
    "gh",
    "glab",
    "dndr",
    "svn",
    "hg",
    "http",
    "https",
    "ws",
    "wss",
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
    "nc",
    "ncat",
    "telnet",
    "rsync",
    "bitsadmin",
    "start-bitstransfer",
    "certutil",
    "urllib",
    "urlopen",
    "requests",
    "httpx",
    "aiohttp",
    "socket",
    "smtplib",
    "ftplib",
    "sockets",
    "webclient",
    "httpclient",
    "webrequest",
    "tcpclient",
    "udpclient",
    "fetch",
    "axios",
    "comobject",
    "xmlhttp",
    "winhttprequest",
    "undici",
    "sendmail",
    "send-mailmessage",
    "test-netconnection",
    "test-connection",
    "resolve-dnsname",
    "nslookup",
    "ping",
    "upload",
    "download",
    "net",
    "dns",
    "rd",
    "erase",
    "ri",
    "rimraf",
    "unlink",
    "unlinksync",
    "rmsync",
    "rmtree",
    "removedirs",
    "remove",
    "truncate",
    "clear-content",
    "clc",
    "clear-item",
    "clear-recyclebin",
    "dd",
    "shred",
    "install",
    "uninstall",
    "upgrade",
    "npx",
    "dlx",
    "bunx",
    "uvx",
    "winget",
    "choco",
    "scoop",
    "apt",
    "brew",
    "add-type",
    "install-module",
    "import-module",
    "cmd",
    "powershell",
    "pwsh",
    "bash",
    "sh",
    "zsh",
    "wsl",
    "iex",
    "invoke-expression",
    "invoke-command",
    "icm",
    "invoke-item",
    "ii",
    "encodedcommand",
    "enc",
    "eval",
    "exec",
    "xargs",
    "source",
    "start",
    "start-process",
    "start-job",
    "saps",
    "subprocess",
    "popen",
    "child_process",
    "spawn",
    "spawnsync",
    "execsync",
    "execfile",
    "system",
    "shellexecute",
    "wscript",
    "cscript",
    "mshta",
    "rundll32",
    "regsvr32",
    "msiexec",
    "wmic",
    "invoke-cimmethod",
    "frombase64string",
    "b64decode",
    "atob",
    "reg",
    "regedit",
    "schtasks",
    "setx",
    "shutdown",
    "restart-computer",
    "stop-computer",
    "taskkill",
    "stop-process",
    "kill",
    "spps",
    "icacls",
    "takeown",
    "attrib",
    "set-acl",
    "chmod",
    "chown",
    "sudo",
    "su",
    "doas",
    "runas",
    "set-executionpolicy",
    "set-itemproperty",
    "netsh",
    "new-service",
    "stop-service",
    "set-service",
    "diskpart",
    "format-volume",
    "mklink",
    "ln",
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
    "heroku",
    "flyctl",
    "psql",
    "mysql",
    "mongosh",
    "redis-cli",
    "migrate",
    "release",
];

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
    fn 카드_210_이_답에서는_그만_묻기가_맡는_명령() {
        let ok = |tool: &str, c: &str| this_turn(tool, &json!({ "command": c }));
        for c in [
            "python -B -m stockapp.seed ..\\prod.db | Out-Null; \"exit $LASTEXITCODE\"",
            "python -B -c \"import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); print(c.execute('select sum(qty) from stock').fetchone())\" $env:TEMP\\r\\a.db",
            "New-Item -ItemType Directory $env:TEMP\\r\\old",
            "Move-Item a.db b.db; Copy-Item c.db a.db; Get-ChildItem -Name",
            "npm test",
            "node --test test/rules.test.js",
        ] {
            assert!(ok("PowerShell", c), "{c}");
        }
        for c in [
            "git push",
            "npm test; git commit -m x",
            "Remove-Item a.db",
            "python -c \"import os; os.remove('a')\"",
            "python -c \"import shutil; shutil.rmtree('a')\"",
            "python -c \"import urllib.request as u; u.urlopen('x')\"",
            "node -e \"fetch('x')\"",
            "Invoke-WebRequest x",
            "$a = New-Object -ComObject MSXML2.XMLHTTP",
            "echo https://example.invalid/a",
            "Copy-Item a \\\\server\\share",
            "npm i left",
            "npm ci",
            "npx tool",
            "pip install x",
            "powershell -enc AAAA",
            "cmd /c dir",
            "Start-Process calc",
            "Get-Content .env",
            "type $HOME\\.ssh\\config",
            "I`nvoke-X a",
            "python deploy.py",
            "taskkill /pid 1",
            "",
        ] {
            assert!(!ok("PowerShell", c) && !ok("Bash", c), "{c}");
        }
        assert!(!ok("Write", "npm test"));
        assert!(!this_turn(
            "Bash",
            &json!({ "command": "npm test", "run_in_background": true })
        ));
        assert!(!this_turn(
            "Bash",
            &json!({ "command": "npm run go", "description": "고객사에 보내기" })
        ));
    }

    #[test]
    fn 카드_210_두_번_허락한_뒤에만_거절하면_걷는다() {
        let mut s = Said::default();
        let run = json!({ "command": "python a.py" });
        let rest = |s: &Said| s.rest("Bash", &run);
        assert!(!s.tired());
        s.answer(true, Keep::Once, "Bash", &run);
        assert!(!s.tired());
        s.answer(true, Keep::Once, "Bash", &run);
        assert!(s.tired() && !rest(&s));
        s.answer(true, Keep::Rest, "Bash", &run);
        assert!(rest(&s));
        s.answer(false, Keep::Once, "Bash", &run);
        assert!(!rest(&s) && !s.tired());
        s.answer(true, Keep::Rest, "Bash", &run);
        assert!(!rest(&s));
    }

    #[test]
    fn 처음_보는_프로그램은_그만_묻기_뒤에도_묻는다() {
        let c = |c: &str| json!({ "command": c });
        let mut s = Said::default();
        s.answer(true, Keep::Once, "PowerShell", &c("python a.py | Out-Null"));
        s.answer(
            true,
            Keep::Rest,
            "PowerShell",
            &c("& \"C:\\Program Files\\T\\tool.exe\" x; Copy-Item a b"),
        );
        for ok in [
            "python b.py",
            "Python.exe -c \"print(1); print(2)\" | out-null",
            "copy-item c d; tool y",
            "$x = python b.py; \"끝 $x\"",
            "$n = 3; $n",
        ] {
            assert!(s.rest("PowerShell", &c(ok)), "{ok}");
        }
        for no in [
            "mosquitto_pub -t a -m b",
            "python b.py; rclone copy a b",
            "python b.py && 送信 x",
            "python b.py | tee x",
            "python \"$(rclone x)\"",
            "python `rclone x`",
            "python 'a",
            "$x = rclone a b",
            "$x = $y = rclone a b",
            "& $x",
            "$w.DownloadString('a')",
            "[IO.File]::Delete('a')",
            "",
        ] {
            assert!(!s.rest("PowerShell", &c(no)), "{no}");
        }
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
