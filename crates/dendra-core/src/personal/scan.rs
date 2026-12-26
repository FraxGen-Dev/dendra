//! |---|---|---|

use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use super::{Kind, hash, mask};
use crate::t;

pub const NEVER_OPEN: &[&str] = &[".credentials.json", "auth.json", "credentials.json"];

pub fn never_open(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    NEVER_OPEN.contains(&lower.as_str()) || lower.starts_with(".env")
}

pub(crate) const MAX_READ: u64 = 1 << 20;

#[derive(Debug, Default)]
pub struct Reader {
    pub opened: Vec<PathBuf>,
    pub notes: Vec<String>,
}

impl Reader {
    pub fn text(&mut self, path: &Path) -> Option<String> {
        let b = self.bytes(path)?;
        let plain16 = looks_utf16(&b);
        match String::from_utf8(b) {
            Ok(t) if !plain16 => Some(t),
            r => {
                let b = match &r {
                    Ok(t) => t.as_bytes(),
                    Err(e) => e.as_bytes(),
                };
                let what = if b.starts_with(&[0xFF, 0xFE]) || b.starts_with(&[0xFE, 0xFF]) {
                    t!("UTF-16으로 저장돼")
                } else if plain16 {
                    t!("UTF-16(BOM 없음)으로 보여")
                } else {
                    t!("UTF-8이 아닌 글자가 있어")
                };
                let note = t!(
                    "{path}은(는) {what} 읽지 않았습니다. 이 파일의 항목은 목록에 없습니다(옮길 수 없음). Claude Code는 이 \
                     파일을 따로 읽을 수 있습니다. UTF-8로 다시 저장하면 목록에 보입니다.",
                    path = path.display(),
                    what = what
                );
                if !self.notes.contains(&note) {
                    self.notes.push(note);
                }
                None
            }
        }
    }

    pub fn bytes(&mut self, path: &Path) -> Option<Vec<u8>> {
        if never_open(path) {
            return None;
        }
        let meta = std::fs::metadata(path).ok()?;
        if !meta.is_file() {
            return None;
        }
        if meta.len() > MAX_READ {
            let note = t!(
                "{path}이(가) {v} MiB를 넘어 읽지 않았습니다. 이 파일의 항목은 목록에 없습니다.",
                path = path.display(),
                v = MAX_READ >> 20
            );
            if !self.notes.contains(&note) {
                self.notes.push(note);
            }
            return None;
        }
        self.opened.push(path.to_path_buf());
        std::fs::read(path).ok()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Home {
    pub claude: PathBuf,
    /// `~/.claude.json`.
    pub claude_json: PathBuf,
    pub codex: PathBuf,
    pub also_claude: Vec<PathBuf>,
    pub warning: Option<String>,
}

pub const ENV_USER_HOME: &str = "DENDRA_USER_HOME";

impl Home {
    pub fn at(dir: &Path) -> Home {
        Home {
            claude: dir.join(".claude"),
            claude_json: dir.join(".claude.json"),
            codex: dir.join(".codex"),
            also_claude: Vec::new(),
            warning: None,
        }
    }

    pub fn from_env() -> Result<Home, String> {
        let var = |k: &str| {
            std::env::var_os(k)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        let real = var(key);
        if let Some(d) = var(ENV_USER_HOME) {
            let mut h = Home::at(&d);
            h.also_claude.extend(real.map(|r| r.join(".claude")));
            h.also_claude.extend(var("CLAUDE_CONFIG_DIR"));
            h.also_claude.retain(|p| *p != h.claude);
            h.warning = Some(t!(
                "{ENV_USER_HOME}가 있어 실제 홈 대신 {d}의 전역 설정을 봅니다(시험용). 실제 홈의 개인 전역 메모리도 \
                 함께 빼지만, 시험이 아니면 이 환경 변수를 지우십시오.",
                ENV_USER_HOME = ENV_USER_HOME,
                d = d.display()
            ));
            return Ok(h);
        }
        let home = real.ok_or_else(|| {
            t!(
                "{key} 환경 변수가 없어 전역 설정을 찾을 수 없습니다",
                key = key
            )
        })?;
        let mut h = Home::at(&home);
        if let Some(c) = var("CLAUDE_CONFIG_DIR") {
            h.claude_json = c.join(".claude.json");
            if c != h.claude {
                h.also_claude.push(h.claude.clone());
            }
            h.claude = c;
        }
        if let Some(c) = var("CODEX_HOME") {
            h.codex = c;
        }
        Ok(h)
    }
}

fn looks_utf16(b: &[u8]) -> bool {
    if b.len() < 4 || !b.len().is_multiple_of(2) {
        return false;
    }
    let zeros = b
        .as_chunks::<2>()
        .0
        .iter()
        .filter(|c| (c[0] == 0) != (c[1] == 0))
        .count();
    zeros * 2 >= b.len() / 2
}

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub id: String,
    pub agent: &'static str,
    pub kind: Kind,
    pub source: String,
    pub title: String,
    pub text: String,
    pub masked: bool,
    pub hash: String,
    pub payload: Payload,
}

impl Found {
    pub fn front(&self) -> Option<Front> {
        match &self.payload {
            Payload::Skill { front, .. } | Payload::Command { front, .. } => Some(*front),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Payload {
    Rule,
    Skill {
        dir: PathBuf,
        rel: String,
        front: Front,
    },
    Command {
        file: PathBuf,
        rel: String,
        front: Front,
    },
    Hook {
        event: String,
        matcher: Option<String>,
        hook: Value,
    },
    Mcp {
        name: String,
        server: Value,
    },
    Permission,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Front {
    pub hooks: bool,
    pub tools: bool,
    pub unclear: bool,
}

impl Front {
    pub fn needs_approval(&self) -> bool {
        self.hooks || self.unclear
    }
}

pub const SAFE_KEYS: &[&str] = &[
    "name",
    "description",
    "when_to_use",
    "argument-hint",
    "arguments",
    "disable-model-invocation",
    "user-invocable",
    "disallowed-tools",
    "model",
    "effort",
    "license",
    "compatibility",
    "version",
];

fn tool_key(k: &str) -> bool {
    let k = k.to_ascii_lowercase();
    k == "allowed-tools" || k == "allowed_tools"
}

struct Parsed {
    front: Front,
    strip: Vec<usize>,
}

fn block_header(v: &str) -> bool {
    let v = v.split(" #").next().unwrap_or("").trim_end();
    let mut c = v.chars();
    matches!(c.next(), Some('|' | '>')) && c.all(|x| x == '-' || x == '+' || x.is_ascii_digit())
}

fn plain_value(v: &str) -> bool {
    let Some(first) = v.chars().next() else {
        return true;
    };
    match first {
        '"' | '\'' => {
            let body = v.split(" #").next().unwrap_or(v).trim_end();
            body.len() >= 2 && body.ends_with(first)
        }
        '{' | '[' | '&' | '*' | '!' | '%' | '@' | '`' | '?' | '|' | '>' => false,
        _ => true,
    }
}

fn odd_char(c: char) -> bool {
    let u = c as u32;
    u < 0x20
        || u == 0x7f
        || (0x80..=0x9f).contains(&u)
        || matches!(u, 0x2028 | 0x2029 | 0xfeff | 0x200b..=0x200d | 0x2060)
}

fn odd_line(n: usize, l: &str) -> bool {
    let l = l.strip_suffix('\r').unwrap_or(l);
    let l = if n == 0 {
        l.strip_prefix('\u{feff}').unwrap_or(l)
    } else {
        l
    };
    l.chars().any(odd_char)
}

fn indented(l: &str) -> bool {
    l.starts_with(' ')
}

fn parse_front(lines: &[&str]) -> Parsed {
    let mut p = Parsed {
        front: Front::default(),
        strip: Vec::new(),
    };
    let clean = |l: &str| l.strip_suffix('\r').unwrap_or(l).to_string();
    let first = lines
        .first()
        .map(|l| clean(l).trim_start_matches('\u{feff}').to_string());
    if first.as_deref().map(str::trim_end) != Some("---") {
        let opens = lines
            .iter()
            .map(|l| clean(l))
            .find(|l| !l.trim().is_empty())
            .is_some_and(|l| {
                l.trim_start_matches('\u{feff}')
                    .trim_start()
                    .starts_with("---")
            });
        p.front.unclear = opens;
        return p;
    }
    let Some(end) = lines
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, l)| clean(l).trim_end() == "---")
        .map(|(i, _)| i)
    else {
        p.front.unclear = true;
        return p;
    };
    if lines[..=end]
        .iter()
        .enumerate()
        .any(|(n, l)| odd_line(n, l))
    {
        p.front.unclear = true;
        return p;
    }
    let mut i = 1;
    while i < end {
        let l = clean(lines[i]);
        i += 1;
        if l.trim().is_empty() || l.trim_start().starts_with('#') {
            continue;
        }
        if l.contains('\t') || indented(&l) {
            p.front.unclear = true;
            continue;
        }
        let Some((k, v)) = l.split_once(':') else {
            p.front.unclear = true;
            continue;
        };
        let key_ok = !k.is_empty()
            && k.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !key_ok || !(v.is_empty() || v.starts_with(' ')) {
            p.front.unclear = true;
            continue;
        }
        let v = v.trim();
        if tool_key(k) {
            p.front.tools = true;
            p.strip.push(i - 1);
            let mut j = i;
            while j < end {
                let n = clean(lines[j]);
                let more = indented(&n) || n.starts_with('-');
                let blank_inside = n.trim().is_empty()
                    && lines[j + 1..end]
                        .iter()
                        .map(|x| clean(x))
                        .find(|x| !x.trim().is_empty())
                        .is_some_and(|x| indented(&x) || x.starts_with('-'));
                if !(more || blank_inside) {
                    break;
                }
                j += 1;
            }
            p.strip.extend(i..j);
            i = j;
            continue;
        }
        if k == "hooks" {
            p.front.hooks = true;
        }
        if !SAFE_KEYS.contains(&k) {
            p.front.unclear = true;
            continue;
        }
        if block_header(v) {
            while i < end {
                let n = clean(lines[i]);
                if indented(&n) || n.trim().is_empty() {
                    i += 1;
                } else {
                    break;
                }
            }
        } else if !plain_value(v) {
            p.front.unclear = true;
        }
    }
    p
}

pub fn front(t: &str) -> Front {
    let lines: Vec<&str> = t.split('\n').collect();
    parse_front(&lines).front
}

pub fn strip_tools(t: &str) -> (String, bool) {
    let lines: Vec<&str> = t.split('\n').collect();
    let p = parse_front(&lines);
    if p.strip.is_empty() {
        return (t.to_string(), false);
    }
    let out: Vec<&str> = lines
        .iter()
        .enumerate()
        .filter(|(i, _)| !p.strip.contains(i))
        .map(|(_, l)| *l)
        .collect();
    (out.join("\n"), true)
}

pub fn scan(home: &Home, r: &mut Reader) -> Vec<Found> {
    let mut out = Vec::new();
    let claude_shown = "~/.claude";
    if let Some(t) = r.text(&home.claude.join("CLAUDE.md")) {
        rules(
            &mut out,
            "claude",
            "CLAUDE.md",
            &format!("{claude_shown}/CLAUDE.md"),
            &t,
        );
    }
    for f in sorted_files(&home.claude.join("rules"), "md") {
        if let (Some(name), Some(t)) = (file_name(&f), r.text(&f)) {
            let key = format!("rules/{}", label(&name));
            rules(
                &mut out,
                "claude",
                &key,
                &format!("{claude_shown}/{key}"),
                &t,
            );
        }
    }
    let skills = home.claude.join("skills");
    let mut dirs: Vec<(PathBuf, String)> = sorted_dirs(&skills)
        .into_iter()
        .filter_map(|d| file_name(&d).map(|n| (d, n)))
        .collect();
    let synced: Vec<(PathBuf, String)> = sorted_dirs(&skills.join("synced"))
        .into_iter()
        .filter_map(|d| file_name(&d).map(|n| (d, format!("synced/{n}"))))
        .collect();
    dirs.extend(synced);
    for (dir, rel) in dirs {
        let Some(t) = r.text(&dir.join("SKILL.md")) else {
            continue;
        };
        let rel = label(&rel);
        let (text, masked) = mask::text(&t);
        let title = mask::text(&skill_title(&t, &rel)).0;
        out.push(Found {
            id: format!("claude:skill:{rel}"),
            agent: "claude",
            kind: Kind::Skill,
            source: format!("{claude_shown}/skills/{rel}"),
            title,
            text,
            masked,
            hash: dir_hash(&dir, &mask::text(&t).0),
            payload: Payload::Skill {
                rel: format!(
                    "skills/{}",
                    skill_slug(&t, rel.rsplit('/').next().unwrap_or(&rel))
                ),
                dir,
                front: front(&t),
            },
        });
    }
    let cmds = home.claude.join("commands");
    for f in walk_md(&cmds, 3) {
        let Ok(rel) = f.strip_prefix(&cmds) else {
            continue;
        };
        let rel = label(&rel.to_string_lossy().replace('\\', "/"));
        let Some(t) = r.text(&f) else { continue };
        let (text, masked) = mask::text(&t);
        let name = rel.trim_end_matches(".md").replace('/', ":");
        out.push(Found {
            id: format!("claude:command:{rel}"),
            agent: "claude",
            kind: Kind::Skill,
            source: format!("{claude_shown}/commands/{rel}"),
            title: mask::text(&t!("/{name} (명령)", name = name)).0,
            text,
            masked,
            hash: hash(mask::text(&t).0.as_bytes()),
            payload: Payload::Command {
                front: front(&t),
                file: f.clone(),
                rel: format!(
                    "commands/{}.md",
                    rel.trim_end_matches(".md")
                        .split('/')
                        .map(|p| slug(p)
                            .unwrap_or_else(|| format!("command-{}", &hash(p.as_bytes())[..6])))
                        .collect::<Vec<_>>()
                        .join("/")
                ),
            },
        });
    }
    if let Some(v) = r
        .text(&home.claude.join("settings.json"))
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
    {
        hooks(&mut out, &v, &format!("{claude_shown}/settings.json"));
        permissions(&mut out, &v, &format!("{claude_shown}/settings.json"));
    }
    if let Some(cj) = claude_json(r, &home.claude_json) {
        for (name, server) in &cj.mcp_servers {
            mcp(&mut out, name, server, None);
        }
        for (project, p) in &cj.projects {
            for (name, server) in &p.mcp_servers {
                mcp(&mut out, name, server, Some(project));
            }
        }
    }
    if let Some(t) = r.text(&home.codex.join("AGENTS.md")) {
        rules(&mut out, "codex", "AGENTS.md", "~/.codex/AGENTS.md", &t);
    }
    out
}

#[derive(Debug, Default, Deserialize)]
struct ClaudeJson {
    #[serde(default, rename = "mcpServers")]
    mcp_servers: serde_json::Map<String, Value>,
    #[serde(default)]
    projects: std::collections::BTreeMap<String, ClaudeJsonProject>,
}

#[derive(Debug, Default, Deserialize)]
struct ClaudeJsonProject {
    #[serde(default, rename = "mcpServers")]
    mcp_servers: serde_json::Map<String, Value>,
}

fn claude_json(r: &mut Reader, path: &Path) -> Option<ClaudeJson> {
    let raw = r.bytes(path)?;
    let cj = serde_json::from_slice::<ClaudeJson>(&raw).ok();
    drop(raw);
    cj
}

fn mcp(out: &mut Vec<Found>, name: &str, server: &Value, project: Option<&str>) {
    let name = &label(name);
    let (m, masked) = mask::json(server);
    let shown = serde_json::to_string(&m).unwrap_or_default();
    let (id, source, scope) = match project {
        None => (
            format!("claude:mcp:{name}"),
            "~/.claude.json".to_string(),
            String::new(),
        ),
        Some(p) => {
            let p = mask::text(p).0;
            (
                format!("claude:mcp:{name}@{}", &hash(p.as_bytes())[..6]),
                t!("~/.claude.json (프로젝트 {p})", p = p),
                t!(", 프로젝트 범위").to_string(),
            )
        }
    };
    out.push(Found {
        id,
        agent: "claude",
        kind: Kind::Mcp,
        source,
        title: mask::text(&format!("{name} ({}{scope})", server_kind(server))).0,
        text: serde_json::to_string_pretty(&m).unwrap_or_default(),
        masked,
        hash: hash(shown.as_bytes()),
        payload: Payload::Mcp {
            name: name.to_string(),
            server: m,
        },
    });
}

pub fn label(name: &str) -> String {
    let m = mask::text(name).0;
    if m == name {
        m
    } else {
        format!("{m}~{}", &hash(name.as_bytes())[..6])
    }
}

fn file_name(p: &Path) -> Option<String> {
    p.file_name().and_then(|n| n.to_str()).map(str::to_string)
}

fn sorted_entries(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| !super::store::is_link(e))
                .map(|e| e.path())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn sorted_files(dir: &Path, ext: &str) -> Vec<PathBuf> {
    sorted_entries(dir)
        .into_iter()
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)))
        .collect()
}

fn sorted_dirs(dir: &Path) -> Vec<PathBuf> {
    sorted_entries(dir)
        .into_iter()
        .filter(|p| {
            p.is_dir() && file_name(p).is_some_and(|n| !n.starts_with('.') && n != "synced")
        })
        .collect()
}

fn walk_md(dir: &Path, depth: usize) -> Vec<PathBuf> {
    let mut out = sorted_files(dir, "md");
    if depth > 0 {
        for d in sorted_dirs(dir) {
            out.extend(walk_md(&d, depth - 1));
        }
    }
    out
}

fn dir_hash(dir: &Path, skill_md: &str) -> String {
    let mut s = skill_md.to_string();
    for f in super::store::files_under(dir) {
        let size = std::fs::metadata(&f).map(|m| m.len()).unwrap_or(0);
        s.push_str(&format!("\n{}:{size}", f.display()));
    }
    hash(s.as_bytes())
}

pub fn skill_slug(t: &str, dir_name: &str) -> String {
    let name = t
        .lines()
        .take(20)
        .find_map(|l| l.strip_prefix("name:"))
        .map(|v| v.trim().trim_matches('"').to_string())
        .unwrap_or_default();
    slug(&name)
        .or_else(|| slug(dir_name))
        .unwrap_or_else(|| format!("skill-{}", &hash(dir_name.as_bytes())[..6]))
}

fn slug(s: &str) -> Option<String> {
    let mut out = String::new();
    for c in s.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').to_string();
    out.chars()
        .any(|c| c.is_ascii_alphanumeric())
        .then_some(out)
}

fn skill_title(t: &str, rel: &str) -> String {
    let field = |k: &str| {
        t.lines().take(20).find_map(|l| {
            l.strip_prefix(k)
                .map(|v| v.trim().trim_matches('"').to_string())
        })
    };
    let name = field("name:").unwrap_or_else(|| rel.to_string());
    match field("description:") {
        Some(d) if !d.is_empty() => format!("{name}: {}", short(&d, 60)),
        _ => name,
    }
}

pub fn short(s: &str, n: usize) -> String {
    let mut out: String = s.chars().take(n).collect();
    if s.chars().count() > n {
        out.push('…');
    }
    out
}

pub fn sections(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut title = "머리말".to_string();
    let mut body = String::new();
    let mut fence = false;
    for line in text.lines() {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = !fence;
        }
        let heading =
            !fence && (t.starts_with("# ") || t.starts_with("## ")) && line.len() - t.len() < 4;
        if heading {
            if !body.trim().is_empty() {
                out.push((title, body.trim_end().to_string()));
            }
            title = t.trim_start_matches('#').trim().to_string();
            body = String::new();
        }
        body.push_str(line);
        body.push('\n');
    }
    if !body.trim().is_empty() {
        out.push((title, body.trim_end().to_string()));
    }
    out
}

fn rules(out: &mut Vec<Found>, agent: &'static str, key: &str, source: &str, text: &str) {
    let mut seen: Vec<String> = Vec::new();
    for (title, chunk) in sections(text) {
        let title = mask::text(&title).0;
        let n = seen.iter().filter(|t| **t == title).count();
        seen.push(title.clone());
        let id = if n == 0 {
            format!("{agent}:rule:{key}#{title}")
        } else {
            format!("{agent}:rule:{key}#{title}#{}", n + 1)
        };
        let (masked_text, masked) = mask::text(&chunk);
        out.push(Found {
            id,
            agent,
            kind: Kind::Rule,
            source: source.to_string(),
            title,
            text: masked_text,
            masked,
            hash: hash(mask::text(&chunk).0.as_bytes()),
            payload: Payload::Rule,
        });
    }
}

fn hooks(out: &mut Vec<Found>, settings: &Value, source: &str) {
    let Some(events) = settings.get("hooks").and_then(Value::as_object) else {
        return;
    };
    for (event, groups) in events {
        for group in groups.as_array().into_iter().flatten() {
            let matcher = group
                .get("matcher")
                .and_then(Value::as_str)
                .filter(|m| !m.is_empty())
                .map(str::to_string);
            for hook in group
                .get("hooks")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let (m, masked) = mask::json(hook);
                let matcher = matcher.as_deref().map(|x| mask::text(x).0);
                let raw = serde_json::to_string(&serde_json::json!({
                    "event": event, "matcher": matcher, "hook": m
                }))
                .unwrap_or_default();
                let what = m
                    .get("command")
                    .or_else(|| m.get("url"))
                    .or_else(|| m.get("prompt"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let ty = m.get("type").and_then(Value::as_str).unwrap_or("command");
                let h = hash(raw.as_bytes());
                out.push(Found {
                    id: format!("claude:hook:{event}:{}", &h[..8]),
                    agent: "claude",
                    kind: Kind::Hook,
                    source: source.to_string(),
                    title: format!(
                        "{event}{} {ty}: {}",
                        matcher
                            .as_ref()
                            .map(|m| format!(" [{m}]"))
                            .unwrap_or_default(),
                        short(what, 60)
                    ),
                    text: serde_json::to_string_pretty(&m).unwrap_or_default(),
                    masked,
                    hash: h,
                    payload: Payload::Hook {
                        event: event.clone(),
                        matcher: matcher.clone(),
                        hook: m,
                    },
                });
            }
        }
    }
}

pub fn permission_id(key: &str, rule: &str) -> String {
    let text = mask::text(rule).0;
    format!(
        "claude:permission:{key}:{}",
        &hash(format!("{key}\n{text}").as_bytes())[..12]
    )
}

fn permissions(out: &mut Vec<Found>, settings: &Value, source: &str) {
    let Some(p) = settings.get("permissions").and_then(Value::as_object) else {
        return;
    };
    let mut seen: Vec<String> = Vec::new();
    let mut push = |key: &str, rule: &str| {
        let (text, masked) = mask::text(rule);
        let base = permission_id(key, rule);
        let n = seen.iter().filter(|s| **s == base).count();
        seen.push(base.clone());
        let id = if n == 0 {
            base
        } else {
            format!("{base}#{}", n + 1)
        };
        out.push(Found {
            id,
            agent: "claude",
            kind: Kind::Permission,
            source: source.to_string(),
            title: format!("{key}: {}", short(&text, 70)),
            hash: hash(text.as_bytes()),
            text,
            masked,
            payload: Payload::Permission,
        });
    };
    for (key, v) in p {
        match v {
            Value::Array(items) => {
                for it in items {
                    if let Some(s) = it.as_str() {
                        push(key, s);
                    }
                }
            }
            Value::String(s) => push(key, s),
            other => push(key, &other.to_string()),
        }
    }
}

fn server_kind(server: &Value) -> String {
    match server.get("type").and_then(Value::as_str) {
        Some(t) => t.to_string(),
        None if server.get("url").is_some() => "http".into(),
        None => "stdio".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 플러그인_skill_폴더_이름은_영문_숫자와_하이픈이다() {
        assert_eq!(
            skill_slug("---\nname: Report Writing\n---\n", "보고서 쓰기"),
            "report-writing"
        );
        assert_eq!(skill_slug("내용만\n", "pdf_tools"), "pdf-tools");
        let k = skill_slug("---\nname: 보고서\n---\n", "보고서 쓰기");
        assert!(k.starts_with("skill-") && k.len() == 12, "{k}");
        assert_eq!(k, skill_slug("", "보고서 쓰기"));
    }

    #[test]
    fn 제목마다_나누고_코드_블록_안은_제목이_아니다() {
        let t = "머리 글\n# 말투\n- 짧게\n## 커밋\n```\n# 코드 안\n```\n### 깊은 제목\n본문\n";
        let s = sections(t);
        let titles: Vec<&str> = s.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(titles, ["머리말", "말투", "커밋"]);
        assert!(s[2].1.contains("# 코드 안") && s[2].1.contains("### 깊은 제목"));
    }

    #[test]
    fn 로그인_정보와_env는_열지_않는다() {
        let p = |s: &str| PathBuf::from(crate::paths::native(s));
        assert!(never_open(&p(r"C:\홈 폴더\.claude\.credentials.json")));
        assert!(never_open(&p(r"C:\홈 폴더\.codex\AUTH.JSON")));
        assert!(never_open(&p(r"C:\홈 폴더\skill\.env.local")));
        assert!(!never_open(&p(r"C:\홈 폴더\.claude\settings.json")));
    }
}
