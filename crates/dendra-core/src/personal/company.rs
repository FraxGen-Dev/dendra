use std::path::{Path, PathBuf};

use crate::t;
use serde_json::Value;

pub const SESSION_DIR: &str = "company/session";
pub const PLUGIN_MANIFEST: &str = ".claude-plugin/plugin.json";
pub const CLAUDE_SETTINGS: &str = "claude-settings.json";
pub const MCP: &str = "mcp.json";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub path: String,
    pub title: String,
    pub required: bool,
    pub body: String,
    pub when: Option<String>,
}

impl Rule {
    pub fn id(&self) -> String {
        format!("company:{}", self.path)
    }
}

pub fn front(text: &str) -> Option<(&str, &str)> {
    let t = text.strip_prefix('\u{feff}').unwrap_or(text);
    let rest = t
        .strip_prefix("---\n")
        .or_else(|| t.strip_prefix("---\r\n"))?;
    let end = rest.find("\n---")?;
    let head = &rest[..end];
    let after = &rest[end + 4..];
    let body = after
        .strip_prefix("\r\n")
        .or_else(|| after.strip_prefix('\n'))
        .unwrap_or(after);
    Some((head, body))
}

pub fn front_value<'a>(head: &'a str, key: &str) -> Option<&'a str> {
    head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        (k.trim() == key).then(|| v.trim())
    })
}

pub fn required(v: Option<&str>) -> bool {
    let Some(v) = v else {
        return false;
    };
    let v = v
        .trim()
        .trim_matches(['"', '\''])
        .trim()
        .to_ascii_lowercase();
    !matches!(v.as_str(), "false" | "no" | "off" | "0")
}

///   ([`RULE_FILE_GUARDS`]).
pub fn rule_place(path: &str) -> bool {
    rule_place_by(path, same_name)
}

fn rule_place_by(path: &str, is: fn(&str, &str) -> bool) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    match parts.as_slice() {
        [top, second, _, ..] if is(top, "board") && is(second, "cards") => false,
        [top, _, ..] if is(top, "company") || is(top, "board") => true,
        [top, name] if is(top, "services") && is(name, "README.md") => true,
        [top, _, name] if is(top, "services") && is(name, "done.md") => true,
        [top, r, name] if is(top, "roles") && is(name, "rules.md") => !r.starts_with(['_', '.']),
        _ => false,
    }
}

pub const RULE_FILE_GUARDS: &[&str] = &["services/README.md", "services/*/done.md"];

const OUTSIDE_SHOWN: usize = 5;

pub fn rules(repo: &Path) -> Vec<Rule> {
    let mut files = Vec::new();
    md_files(repo, &mut files);
    files.sort();
    files
        .into_iter()
        .filter_map(|f| {
            let rel = f
                .strip_prefix(repo)
                .ok()?
                .to_string_lossy()
                .replace('\\', "/");
            if !rule_place(&rel) {
                return None;
            }
            let text = std::fs::read_to_string(&f).ok()?;
            rule_of(rel, &text)
        })
        .collect()
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleSet {
    pub rules: Vec<Rule>,
    pub outside: Vec<String>,
}

impl RuleSet {
    pub fn outside_note(&self) -> Option<String> {
        if self.outside.is_empty() {
            return None;
        }
        let mut shown: Vec<String> = self
            .outside
            .iter()
            .take(OUTSIDE_SHOWN)
            .map(|p| shown_path(p))
            .collect();
        if self.outside.len() > OUTSIDE_SHOWN {
            shown.push(crate::t!(
                "외 {n}개",
                n = self.outside.len() - OUTSIDE_SHOWN
            ));
        }
        Some(crate::t!(
            "규칙 머리(kind: rule)가 있지만 규칙 자리 밖이라 회사 규칙으로 싣지 않았습니다: {files}. 회사 규칙이면 \
             company/rules/ 아래로 옮겨 커밋하고, 아니면 머리의 kind: rule 줄을 지우십시오.",
            files = shown.join(", ")
        ))
    }
}

fn shown_path(p: &str) -> String {
    const MAX: usize = 120;
    let clean: String = p.chars().filter(|c| !c.is_control()).collect();
    if clean.chars().count() > MAX {
        format!("{}…", clean.chars().take(MAX).collect::<String>())
    } else {
        clean
    }
}

pub fn rules_in(repo: &Path, snap: &Snapshot) -> Result<RuleSet, String> {
    let mut picked: Vec<&Entry> = snap
        .entries
        .iter()
        .filter(|e| {
            let parts: Vec<&str> = e.path.split('/').collect();
            let (name, dirs) = parts.split_last().expect("빈 경로 없음");
            name.to_ascii_lowercase().ends_with(".md")
                && dirs
                    .iter()
                    .all(|d| !d.starts_with('.') && *d != "_template")
        })
        .collect();
    picked.sort_by(|a, b| a.path.split('/').cmp(b.path.split('/')));
    let texts = snap.read(repo, &picked)?;
    let mut set = RuleSet::default();
    for (e, b) in picked.iter().zip(texts) {
        let Ok(text) = String::from_utf8(b) else {
            continue;
        };
        let Some(rule) = rule_of(e.path.clone(), &text) else {
            continue;
        };
        if rule_place(&e.path) {
            set.rules.push(rule);
        } else {
            set.outside.push(e.path.clone());
        }
    }
    Ok(set)
}

pub fn guarded_place(path: &str, plugin: Option<&CompanyPlugin>) -> bool {
    let is = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let parts: Vec<&str> = path.split('/').collect();
    let Some((name, _)) = parts.split_last() else {
        return true;
    };
    let top = parts[0];
    parts.iter().any(|p| p.starts_with('.'))
        || ["roles", "board", "company", "hooks", "skills"]
            .iter()
            .any(|d| is(top, d))
        || rule_place_by(path, |a, b| a.eq_ignore_ascii_case(b))
        || AGENT_DOCS.iter().any(|d| is(name, d))
        || is(path, "CODEOWNERS")
        || is(path, "docs/CODEOWNERS")
        || plugin.is_some_and(|cp| {
            cp.parts.iter().any(|p| is(top, p))
                || (cp.root_skills && parts.len() <= 2 && is(name, "SKILL.md"))
        })
}

pub const AGENT_DOCS: &[&str] = &[
    "CLAUDE.md",
    "CLAUDE.local.md",
    "AGENTS.md",
    "AGENTS.override.md",
];

const PLAIN_CHARS: usize = 4_000;

pub fn is_plain_rule(path: &str, text: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    let (Some((name, _)), [top, dir, ..]) = (parts.split_last(), parts.as_slice()) else {
        return false;
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    parts.len() >= 3
        && same_name(top, "company")
        && (same_name(dir, "style")
            || (same_name(dir, "rules") && !name.eq_ignore_ascii_case("README.md")))
        && name.to_ascii_lowercase().ends_with(".md")
        && !text.starts_with("---")
        && !text.trim().is_empty()
}

pub fn has_rule_head(text: &str) -> bool {
    front(text).is_some_and(|(head, _)| front_value(head, "kind") == Some("rule"))
}

fn rule_of(path: String, text: &str) -> Option<Rule> {
    let (head, body) = if is_plain_rule(&path, text) {
        ("", text.strip_prefix('\u{feff}').unwrap_or(text))
    } else {
        front(text).filter(|(head, _)| front_value(head, "kind") == Some("rule"))?
    };
    let title = body
        .lines()
        .find_map(|l| l.strip_prefix("# ").map(|t| t.trim().to_string()))
        .unwrap_or_else(|| path.clone());
    let when = on_demand(head)
        .or_else(|| {
            (head.is_empty() && body.chars().count() > PLAIN_CHARS)
                .then(|| title.chars().take(200).collect())
        })
        .filter(|_| !always_loaded(&path));
    Some(Rule {
        path,
        title,
        required: required(front_value(head, "required")),
        body: body.trim().to_string(),
        when,
    })
}

pub const ALWAYS_LOADED: [&str; 9] = [
    "company/rules/security.md",
    "company/rules/approvals.md",
    "company/rules/external.md",
    "company/rules/no-ask.md",
    "company/rules/budget.md",
    "company/rules/unattended.md",
    "board/handoff.md",
    "company/session/",
    crate::agent::COMPANY_FILE,
];

pub fn always_loaded(path: &str) -> bool {
    let low = path.replace('\\', "/").to_lowercase();
    ALWAYS_LOADED.iter().any(|p| low.starts_with(p))
}

pub fn on_demand(head: &str) -> Option<String> {
    let load = front_value(head, "load")?
        .trim_matches(['"', '\''])
        .trim()
        .to_ascii_lowercase();
    if load != "on-demand" {
        return None;
    }
    let when: String = front_value(head, "when")?
        .trim_matches(['"', '\''])
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(200)
        .collect();
    let when = when.trim();
    (!when.is_empty()).then(|| when.to_string())
}

fn md_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if p.is_dir() {
            if !name.starts_with('.') && name != "_template" {
                md_files(&p, out);
            }
        } else if name.to_ascii_lowercase().ends_with(".md") {
            out.push(p);
        }
    }
}

pub fn session_json(repo: &Path, name: &str) -> Result<Option<Value>, String> {
    let p = repo.join("company").join("session").join(name);
    match std::fs::read_to_string(&p) {
        Ok(t) => {
            let v: Value = serde_json::from_str(&t).map_err(|e| {
                t!(
                    "회사 세션 설정을 읽을 수 없습니다: {p}: {e}",
                    p = p.display(),
                    e = e
                )
            })?;
            if !v.is_object() {
                return Err(t!(
                    "회사 세션 설정은 JSON 객체여야 합니다: {p}",
                    p = p.display()
                ));
            }
            Ok(Some(v))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(t!(
            "회사 세션 설정을 읽을 수 없습니다: {p}: {e}",
            p = p.display(),
            e = e
        )),
    }
}

/// "a folder of plugins loads each child").
pub fn plugin_dir(repo: &Path) -> Option<PathBuf> {
    PLUGIN_MANIFEST
        .split('/')
        .fold(repo.to_path_buf(), |p, s| p.join(s))
        .is_file()
        .then(|| repo.to_path_buf())
}

const GIT_TIME: std::time::Duration = std::time::Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Head,
    Tree,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    oid: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub source: Source,
    pub rev: Option<String>,
    pub entries: Vec<Entry>,
}

impl Snapshot {
    pub fn of(repo: &Path) -> Result<Snapshot, String> {
        if !repo.join(".git").exists() {
            let mut entries = Vec::new();
            walk_tree(repo, repo, &mut entries);
            return Ok(Snapshot {
                source: Source::Tree,
                rev: None,
                entries,
            });
        }
        let Some(head) = Snapshot::head(repo)? else {
            return Ok(Snapshot {
                source: Source::Head,
                rev: None,
                entries: Vec::new(),
            });
        };
        Snapshot::at(repo, &head)
    }

    pub fn head(repo: &Path) -> Result<Option<String>, String> {
        if !repo.join(".git").exists() {
            return Ok(None);
        }
        crate::git::head(repo, GIT_TIME)
            .map_err(|_| crate::t!("지식 저장소의 커밋을 읽지 못했습니다(git rev-parse).").into())
    }

    pub fn at(repo: &Path, rev: &str) -> Result<Snapshot, String> {
        if let Some(entries) = kept(|k| k.list(repo, rev)) {
            return Ok(Snapshot {
                source: Source::Head,
                rev: Some(rev.to_string()),
                entries,
            });
        }
        let o = || crate::git::Opts::new(GIT_TIME).read_only();
        let out = crate::git::text(repo, &["ls-tree", "-r", "-z", rev], &o())?;
        let mut entries = Vec::new();
        for rec in out.split('\0').filter(|r| !r.is_empty()) {
            let Some((meta, path)) = rec.split_once('\t') else {
                continue;
            };
            let m: Vec<&str> = meta.split_whitespace().collect();
            let [mode, kind, oid] = m.as_slice() else {
                continue;
            };
            if *kind != "blob" || *mode == "120000" || !safe_rel(path) {
                continue;
            }
            entries.push(Entry {
                path: path.to_string(),
                oid: Some((*oid).to_string()),
            });
        }
        if crate::git::is_oid(rev) {
            kept(|k| k.keep_list(repo, rev, &entries));
        }
        Ok(Snapshot {
            source: Source::Head,
            rev: crate::git::is_oid(rev).then(|| rev.to_string()),
            entries,
        })
    }

    fn sizes(&self, repo: &Path, files: &[&Entry]) -> Result<Vec<u64>, String> {
        if files.is_empty() {
            return Ok(Vec::new());
        }
        if self.source == Source::Tree {
            return files
                .iter()
                .map(|e| {
                    std::fs::metadata(e.path.split('/').fold(repo.to_path_buf(), |p, s| p.join(s)))
                        .map(|m| m.len())
                        .map_err(|err| format!("{}: {err}", e.path))
                })
                .collect();
        }
        let out = Snapshot::cat(repo, "--batch-check", files)?;
        let text = String::from_utf8_lossy(&out);
        let got: Vec<u64> = text
            .lines()
            .map(|l| match l.split(' ').collect::<Vec<_>>()[..] {
                [_, "blob", n] => n.parse().map_err(|_| l),
                _ => Err(l),
            })
            .collect::<Result<_, _>>()
            .map_err(|head| {
                crate::t!("git cat-file 출력을 읽지 못했습니다: {head}", head = head)
            })?;
        if got.len() != files.len() {
            return Err(crate::t!("git cat-file 출력이 잘렸습니다.").into());
        }
        Ok(got)
    }

    pub fn read(&self, repo: &Path, files: &[&Entry]) -> Result<Vec<Vec<u8>>, String> {
        if files.is_empty() {
            return Ok(Vec::new());
        }
        if self.source == Source::Tree {
            return files
                .iter()
                .map(|e| {
                    std::fs::read(e.path.split('/').fold(repo.to_path_buf(), |p, s| p.join(s)))
                        .map_err(|err| format!("{}: {err}", e.path))
                })
                .collect();
        }
        let mut have: Vec<Option<Vec<u8>>> = kept(|k| {
            files
                .iter()
                .map(|e| e.oid.as_ref().and_then(|o| k.files.get(o).cloned()))
                .collect()
        });
        let miss: Vec<&Entry> = files
            .iter()
            .zip(&have)
            .filter(|(_, h)| h.is_none())
            .map(|(e, _)| *e)
            .collect();
        if !miss.is_empty() {
            let part = miss.len().div_ceil(super::spread::threads(miss.len()));
            let parts: Vec<&[&Entry]> = miss.chunks(part).collect();
            let mut new = Vec::with_capacity(miss.len());
            for got in super::spread::few(&parts, |p| Snapshot::read_git(repo, p)) {
                new.extend(got?);
            }
            let mut new = new.into_iter();
            kept(|k| {
                for (e, slot) in files.iter().zip(&mut have).filter(|(_, h)| h.is_none()) {
                    *slot = new.next();
                    if let (Some(oid), Some(b)) = (&e.oid, slot) {
                        k.keep_file(oid, b);
                    }
                }
            });
        }
        Ok(have.into_iter().map(Option::unwrap_or_default).collect())
    }

    pub fn read_once(
        &self,
        repo: &Path,
        files: &[&Entry],
        most: impl Fn(&str) -> usize,
    ) -> Result<Vec<Option<Vec<u8>>>, String> {
        if files.is_empty() || self.source == Source::Tree {
            return Ok(vec![None; files.len()]);
        }
        let sizes = Snapshot::cat(repo, "--batch-check=%(objectsize)", files)?;
        let sizes = String::from_utf8_lossy(&sizes);
        let mut small = sizes
            .lines()
            .zip(files)
            .map(|(n, e)| n.trim().parse::<usize>().is_ok_and(|n| n <= most(&e.path)));
        let fits: Vec<bool> = files.iter().map(|_| small.next() == Some(true)).collect();
        let picked: Vec<&Entry> = files
            .iter()
            .zip(&fits)
            .filter(|(_, f)| **f)
            .map(|(e, _)| *e)
            .collect();
        let mut got = if picked.is_empty() {
            Vec::new()
        } else {
            Snapshot::read_git(repo, &picked)?
        }
        .into_iter();
        Ok(fits
            .into_iter()
            .map(|f| f.then(|| got.next()).flatten())
            .collect())
    }

    fn cat(repo: &Path, how: &str, files: &[&Entry]) -> Result<Vec<u8>, String> {
        let mut input = String::new();
        for e in files {
            input.push_str(e.oid.as_deref().unwrap_or_default());
            input.push('\n');
        }
        let out = crate::git::run(
            repo,
            &["cat-file", how],
            &crate::git::Opts::new(GIT_TIME)
                .read_only()
                .stdin(input.into_bytes()),
        )
        .map_err(|_| crate::t!("지식 저장소의 커밋된 파일을 읽지 못했습니다(git cat-file)."))?;
        if !out.success {
            return Err(crate::t!(
                "지식 저장소의 커밋된 파일을 읽지 못했습니다: {detail}",
                detail = out.detail()
            ));
        }
        Ok(out.stdout)
    }

    fn read_git(repo: &Path, files: &[&Entry]) -> Result<Vec<Vec<u8>>, String> {
        let b = Snapshot::cat(repo, "--batch", files)?;
        let mut at = 0;
        let mut got = Vec::with_capacity(files.len());
        for _ in files {
            let nl = b[at..]
                .iter()
                .position(|c| *c == b'\n')
                .map(|n| at + n)
                .ok_or(crate::t!("git cat-file 출력이 잘렸습니다."))?;
            let head = String::from_utf8_lossy(&b[at..nl]).into_owned();
            let size: usize = head
                .rsplit(' ')
                .next()
                .and_then(|n| n.parse().ok())
                .filter(|_| head.split(' ').nth(1) == Some("blob"))
                .ok_or_else(|| {
                    crate::t!("git cat-file 출력을 읽지 못했습니다: {head}", head = head)
                })?;
            let start = nl + 1;
            let end = start + size;
            if end > b.len() {
                return Err(crate::t!("git cat-file 출력이 잘렸습니다.").into());
            }
            got.push(b[start..end].to_vec());
            at = end + 1;
        }
        Ok(got)
    }
}

const KEEP_BYTES: usize = 2 * 1024 * 1024;
const KEEP_FILE: usize = 256 * 1024;
const KEEP_LISTS: usize = 12;

#[derive(Default)]
struct Kept {
    lists: Vec<(PathBuf, String, Vec<Entry>)>,
    files: std::collections::HashMap<String, Vec<u8>>,
    bytes: usize,
}

impl Kept {
    fn list(&self, repo: &Path, rev: &str) -> Option<Vec<Entry>> {
        self.lists
            .iter()
            .find(|(p, r, _)| p == repo && r == rev)
            .map(|(_, _, e)| e.clone())
    }

    fn keep_list(&mut self, repo: &Path, rev: &str, entries: &[Entry]) {
        if self.list(repo, rev).is_some() {
            return;
        }
        if self.lists.len() >= KEEP_LISTS {
            self.lists.remove(0);
        }
        self.lists
            .push((repo.to_path_buf(), rev.to_string(), entries.to_vec()));
    }

    fn keep_file(&mut self, oid: &str, bytes: &[u8]) {
        if bytes.len() > KEEP_FILE || self.files.contains_key(oid) {
            return;
        }
        if self.bytes + bytes.len() > KEEP_BYTES {
            self.files.clear();
            self.bytes = 0;
        }
        self.bytes += bytes.len();
        self.files.insert(oid.to_string(), bytes.to_vec());
    }
}

fn kept<T>(f: impl FnOnce(&mut Kept) -> T) -> T {
    static KEPT: std::sync::LazyLock<std::sync::Mutex<Kept>> =
        std::sync::LazyLock::new(Default::default);
    f(&mut KEPT.lock().unwrap_or_else(|e| e.into_inner()))
}

pub fn safe_rel(path: &str) -> bool {
    !path.is_empty()
        && path.split('/').all(|p| {
            !p.is_empty()
                && p != "."
                && p != ".."
                && !p.eq_ignore_ascii_case(".git")
                && !p.contains(['\\', ':'])
                && !p.chars().any(char::is_control)
        })
}

fn walk_tree(repo: &Path, dir: &Path, out: &mut Vec<Entry>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        if super::store::is_link(&e) || e.file_name().eq_ignore_ascii_case(".git") {
            continue;
        }
        let p = e.path();
        if p.is_dir() {
            walk_tree(repo, &p, out);
        } else if let (Ok(rel), Ok(_)) = (p.strip_prefix(repo), e.metadata()) {
            out.push(Entry {
                path: rel.to_string_lossy().replace('\\', "/"),
                oid: None,
            });
        }
    }
}

fn same_name(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

fn under_name(path: &str, dir: &str) -> bool {
    path.len() > dir.len() + 1
        && path.as_bytes()[dir.len()] == b'/'
        && path.is_char_boundary(dir.len())
        && same_name(&path[..dir.len()], dir)
}

pub const PLUGIN_PARTS: &[&str] = &[".claude-plugin", "skills", "hooks"];

pub const PLUGIN_MAX_FILES: usize = super::store::MAX_FILES;
pub const PLUGIN_MAX_DEPTH: usize = super::store::MAX_DEPTH;
pub const PLUGIN_MAX_BYTES: u64 = super::scan::MAX_READ;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompanyPlugin {
    pub parts: Vec<String>,
    pub root_skills: bool,
    pub files: Vec<(String, Vec<u8>)>,
    pub over: Option<String>,
    pub hooks: bool,
    pub notes: Vec<String>,
}

pub fn plugin_hooks(repo: &Path) -> Result<bool, String> {
    let snap = Snapshot::of(repo)?;
    let Some(manifest) = manifest_of(&snap) else {
        return Ok(false);
    };
    Ok(hooks_dir(&snap)
        || snap
            .read(repo, &[manifest])
            .map_or(true, |b| names_hooks(&b[0])))
}

fn manifest_of(snap: &Snapshot) -> Option<&Entry> {
    snap.entries
        .iter()
        .find(|e| same_name(&e.path, PLUGIN_MANIFEST))
}

fn hooks_dir(snap: &Snapshot) -> bool {
    snap.entries
        .iter()
        .any(|e| under_name(&e.path, "hooks") || same_name(&e.path, "hooks"))
}

fn names_hooks(manifest: &[u8]) -> bool {
    serde_json::from_slice::<Value>(manifest).is_ok_and(|v| v.get("hooks").is_some())
}

pub fn plugin_files(repo: &Path, snap: &Snapshot) -> Option<CompanyPlugin> {
    let manifest = manifest_of(snap)?;
    let mut cp = CompanyPlugin {
        parts: PLUGIN_PARTS.iter().map(|s| (*s).to_string()).collect(),
        root_skills: false,
        files: Vec::new(),
        over: None,
        hooks: hooks_dir(snap),
        notes: Vec::new(),
    };
    let fail = |cp: &mut CompanyPlugin, why: String| {
        cp.files.clear();
        cp.over = Some(why);
    };
    match snap.read(repo, &[manifest]) {
        Ok(b) => {
            cp.hooks |= names_hooks(&b[0]);
            if let Ok(v) = serde_json::from_slice::<Value>(&b[0]) {
                let mut found = Vec::new();
                manifest_paths(&v, &mut found);
                for f in found {
                    if f.is_empty() {
                        cp.root_skills = true;
                        add_part(&mut cp.parts, "SKILL.md");
                        let tops: Vec<String> = snap
                            .entries
                            .iter()
                            .filter_map(|e| {
                                let (d, rest) = e.path.split_once('/')?;
                                same_name(rest, "SKILL.md").then(|| d.to_string())
                            })
                            .collect();
                        for d in tops {
                            add_part(&mut cp.parts, &d);
                        }
                    } else {
                        add_part(&mut cp.parts, &f);
                    }
                }
            }
        }
        Err(e) => {
            cp.hooks = true;
            fail(&mut cp, e);
            return Some(cp);
        }
    }
    let mut done: Vec<String> = Vec::new();
    while let Some(part) = cp.parts.iter().find(|p| !done.contains(p)).cloned() {
        done.push(part.clone());
        let picked: Vec<&Entry> = snap
            .entries
            .iter()
            .filter(|e| same_name(&e.path, &part) || under_name(&e.path, &part))
            .filter(|e| !cp.files.iter().any(|(p, _)| *p == e.path))
            .collect();
        let sizes = match snap.sizes(repo, &picked) {
            Ok(n) => n,
            Err(e) => {
                fail(&mut cp, e);
                return Some(cp);
            }
        };
        if let Some((e, size)) = picked
            .iter()
            .zip(sizes)
            .find(|(_, size)| *size > PLUGIN_MAX_BYTES)
        {
            fail(
                &mut cp,
                crate::t!(
                    "회사 skill 파일이 너무 큽니다({size}바이트, 끝 {max}): {path}",
                    size = size,
                    max = PLUGIN_MAX_BYTES,
                    path = e.path
                ),
            );
            return Some(cp);
        }
        if let Some(e) = picked
            .iter()
            .find(|e| e.path.split('/').count() > PLUGIN_MAX_DEPTH + 1)
        {
            fail(
                &mut cp,
                crate::t!(
                    "회사 skill 폴더가 너무 깊습니다(끝 {max}): {path}",
                    max = PLUGIN_MAX_DEPTH,
                    path = e.path
                ),
            );
            return Some(cp);
        }
        if cp.files.len() + picked.len() > PLUGIN_MAX_FILES {
            fail(
                &mut cp,
                crate::t!(
                    "회사 skill 파일이 너무 많습니다(끝 {max}개).",
                    max = PLUGIN_MAX_FILES
                ),
            );
            return Some(cp);
        }
        let texts = match snap.read(repo, &picked) {
            Ok(t) => t,
            Err(e) => {
                fail(&mut cp, e);
                return Some(cp);
            }
        };
        for (e, bytes) in picked.iter().zip(texts) {
            let (refs, loose) = root_refs(&bytes);
            if loose && !e.path.to_ascii_lowercase().ends_with(".md") {
                cp.notes.push(crate::t!(
                    "회사 플러그인 파일 {path}이(가) 플러그인 폴더(CLAUDE_PLUGIN_ROOT)를 Dendra가 따라갈 수 없는 꼴로 \
                     가리킵니다. 가리킨 파일이 사본에 없으면 그 훅이나 명령은 돌지 않습니다. \
                     {form} 꼴로 적으십시오.",
                    path = shown_path(&e.path),
                    form = "${CLAUDE_PLUGIN_ROOT}/…"
                ));
            }
            for r in refs {
                if let Some((head, _)) = r.split_once(' ') {
                    add_part(&mut cp.parts, head);
                }
                add_part(&mut cp.parts, &r);
            }
            cp.files.push((e.path.clone(), bytes));
        }
    }
    cp.files.sort_by(|a, b| a.0.cmp(&b.0));
    Some(cp)
}

fn add_part(parts: &mut Vec<String>, name: &str) {
    let n = name.trim();
    if n.is_empty()
        || n == "."
        || n == ".."
        || n.eq_ignore_ascii_case(".git")
        || n.contains(['/', '\\', ':'])
    {
        return;
    }
    if !parts.iter().any(|p| p == n) {
        parts.push(n.to_string());
    }
}

fn manifest_paths(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => {
            if s == "." || s == "./" {
                out.push(String::new());
            } else if let Some(rest) = s.strip_prefix("./")
                && !s.contains("..")
            {
                let first = rest.split(['/', '\\']).next().unwrap_or_default();
                if !first.is_empty() {
                    out.push(first.to_string());
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| manifest_paths(x, out)),
        Value::Object(m) => m.values().for_each(|x| manifest_paths(x, out)),
        _ => {}
    }
}

fn root_refs(bytes: &[u8]) -> (Vec<String>, bool) {
    const NAME: &str = "CLAUDE_PLUGIN_ROOT";
    let Ok(text) = std::str::from_utf8(bytes) else {
        return (Vec::new(), false);
    };
    let mut out = Vec::new();
    let mut loose = false;
    for (i, _) in text.match_indices(NAME) {
        let before = &text[..i];
        let mut rest = &text[i + NAME.len()..];
        if before.ends_with("${") {
            match rest.strip_prefix('}') {
                Some(r) => rest = r,
                None => {
                    loose = true;
                    continue;
                }
            }
        } else if before.ends_with('%') {
            match rest.strip_prefix('%') {
                Some(r) => rest = r,
                None => {
                    loose = true;
                    continue;
                }
            }
        } else if !(before.ends_with('$') || before.to_ascii_lowercase().ends_with("$env:"))
            || rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        {
            continue;
        }
        let rest = rest
            .strip_prefix("\\\"")
            .or_else(|| rest.strip_prefix(['"', '\'']))
            .unwrap_or(rest);
        let Some(rest) = rest
            .strip_prefix("\\\\")
            .or_else(|| rest.strip_prefix(['/', '\\']))
        else {
            loose = true;
            continue;
        };
        let name: String = rest
            .chars()
            .take_while(|c| !matches!(c, '/' | '\\' | '"' | '\'' | '`' | ')' | '\n' | '\r' | '\t'))
            .collect();
        if name.is_empty() {
            loose = true;
        } else {
            out.push(name);
        }
    }
    (out, loose)
}

#[cfg(test)]
mod kept_tests {
    use super::*;
    use crate::git::{STARTED, text_in};

    fn ok(dir: &Path, args: &[&str]) -> String {
        let who = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
        text_in(dir, &[&who, args].concat()).unwrap()
    }

    fn all(repo: &Path) -> (Vec<(String, String)>, usize) {
        let before = STARTED.get();
        let snap = Snapshot::of(repo).unwrap();
        let files: Vec<&Entry> = snap.entries.iter().collect();
        let texts = snap.read(repo, &files).unwrap();
        let got = files
            .iter()
            .zip(texts)
            .map(|(e, b)| (e.path.clone(), String::from_utf8(b).unwrap()))
            .collect();
        (got, STARTED.get() - before)
    }

    #[test]
    fn 바뀌지_않은_지식은_git을_켜지_않고_다시_읽는다() {
        let s = crate::scratch::Scratch::new("잡아 둔 지식");
        let repo = s.join("회사 지식");
        std::fs::create_dir_all(repo.join("company")).unwrap();
        let put = |name: &str, text: &str| std::fs::write(repo.join(name), text).unwrap();
        let commit = || {
            ok(&repo, &["add", "-A"]);
            ok(&repo, &["commit", "-q", "-m", "고침"]);
        };
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        ok(&repo, &["init", "-q", "-b", "main"]);
        ok(&repo, &["config", "core.autocrlf", "false"]);
        put("company/값.md", "가격은 900만 원\n");
        put("company/빈.md", "");
        commit();
        let first = all(&repo).0;
        assert_eq!(first.len(), 2);
        assert!(first.contains(&pair("company/값.md", "가격은 900만 원\n")));
        assert!(first.contains(&pair("company/빈.md", "")));
        assert_eq!(all(&repo), (first.clone(), 0));

        put("company/값.md", "가격은 1,000만 원\n");
        assert_eq!(all(&repo), (first.clone(), 0));
        commit();
        let (second, n) = all(&repo);
        assert!(second.contains(&pair("company/값.md", "가격은 1,000만 원\n")));
        assert!(second.contains(&pair("company/빈.md", "")));
        assert_eq!(n, 2);
        assert_eq!(all(&repo), (second, 0));
        ok(&repo, &["reset", "-q", "--hard", "HEAD~1"]);
        assert_eq!(all(&repo).0, first);
        std::fs::remove_file(repo.join("company/빈.md")).unwrap();
        commit();
        assert_eq!(all(&repo).0, [pair("company/값.md", "가격은 900만 원\n")]);
    }

    #[test]
    fn 잡아_두는_양에_끝이_있다() {
        let mut k = Kept::default();
        k.keep_file("큰", &vec![0; KEEP_FILE + 1]);
        assert!(k.files.is_empty());
        for i in 0..40 {
            k.keep_file(&i.to_string(), &vec![0; KEEP_FILE]);
            assert!(k.bytes <= KEEP_BYTES);
            assert_eq!(k.bytes, k.files.values().map(Vec::len).sum::<usize>());
            assert!(k.files.contains_key(&i.to_string()));
        }
        for i in 0..KEEP_LISTS + 5 {
            k.keep_list(Path::new("가"), &i.to_string(), &[]);
        }
        assert_eq!(k.lists.len(), KEEP_LISTS);
        assert!(
            k.list(Path::new("가"), &(KEEP_LISTS + 4).to_string())
                .is_some()
        );
        assert!(k.list(Path::new("가"), "0").is_none());
        assert!(k.list(Path::new("나"), "9").is_none());
    }
}
