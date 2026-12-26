use std::fs::File;
use std::path::{Path, PathBuf};

use crate::personal::company;

pub fn sensitive_name(name: &str) -> bool {
    let n = name.to_lowercase();
    let words = n.replace("secretar", " ");
    const DIRS: [&str; 7] = [
        ".git", ".claude", ".codex", ".ssh", ".aws", ".gnupg", "secrets",
    ];
    const PARTS: [&str; 12] = [
        "secret",
        "password",
        "passwd",
        "credential",
        "token",
        "apikey",
        "api_key",
        "api-key",
        "_account",
        "serviceaccount",
        "service-account",
        "privatekey",
    ];
    const KOREAN: [&str; 3] = ["비밀번호", "암호", "계정"];
    const EXTS: [&str; 13] = [
        ".env",
        ".pem",
        ".key",
        ".pfx",
        ".p12",
        ".ppk",
        ".kdbx",
        ".jks",
        ".keystore",
        ".asc",
        ".gpg",
        ".pgp",
        "_k.txt",
    ];
    DIRS.contains(&n.as_str())
        || crate::personal::scan::never_open(Path::new(name))
        || crate::worktree::secret_like(name)
        || PARTS.iter().chain(&KOREAN).any(|p| words.contains(p))
        || EXTS.iter().any(|e| n.ends_with(e))
}

const TOOL_DIRS: [&str; 3] = ["skills", "agents", "commands"];

fn tool_dir(name: &str) -> bool {
    TOOL_DIRS.iter().any(|d| name.eq_ignore_ascii_case(d))
}

fn claude_dir(name: &str) -> bool {
    name.eq_ignore_ascii_case(".claude")
}

fn plain_name(n: &str) -> bool {
    let stem = n.split('.').next().unwrap_or_default().trim_end();
    let device = ["con", "prn", "aux", "nul", "conin$", "conout$"]
        .iter()
        .any(|d| stem.eq_ignore_ascii_case(d))
        || (stem.len() >= 4
            && ["com", "lpt"]
                .iter()
                .any(|d| stem.get(..3).is_some_and(|h| h.eq_ignore_ascii_case(d)))
            && stem.chars().count() == 4);
    !(sensitive_name(n) || n.contains(':') || n.ends_with(['.', ' ']) || device)
}

pub fn company_rule(repo: &Path, deny_too: bool, hit: impl Fn(&str) -> bool) -> bool {
    let settings = match company::session_json(repo, company::CLAUDE_SETTINGS) {
        Ok(Some(v)) => v,
        Ok(None) => return false,
        Err(_) => return true,
    };
    let keys: &[&str] = if deny_too {
        &["/permissions/ask", "/permissions/deny"]
    } else {
        &["/permissions/ask"]
    };
    keys.iter()
        .filter_map(|k| settings.pointer(k))
        .any(|v| match v.as_array() {
            Some(a) => a.iter().any(|r| r.as_str().is_none_or(&hit)),
            None => !v.is_null(),
        })
}

pub fn company_asks_writes(repo: &Path) -> bool {
    let mode = company::session_json(repo, company::CLAUDE_SETTINGS)
        .ok()
        .flatten()
        .is_some_and(|v| v.pointer("/permissions/defaultMode").is_some());
    mode || company_rule(repo, false, |rule| {
        let tool = rule.split('(').next().unwrap_or_default().trim();
        tool.starts_with('*') || ["Edit", "Write", "MultiEdit", "NotebookEdit"].contains(&tool)
    })
}

pub fn read_rule(rule: &str) -> bool {
    let tool = rule.split('(').next().unwrap_or_default().trim();
    tool.starts_with('*') || ["Read", "Grep", "Glob"].contains(&tool)
}

#[derive(Debug, Default, Clone)]
pub struct Scope {
    pub roots: Vec<PathBuf>,
    pub work: Option<PathBuf>,
    pub cards: Vec<PathBuf>,
    pub data: Option<PathBuf>,
    pub drafts: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refused;

impl Scope {
    pub fn work_folder(dir: &Path, data: Option<&Path>, home: Option<&Path>) -> Option<PathBuf> {
        let dir = crate::paths::final_path(dir).ok()?;
        dir.parent()?;
        let holds = |x: Option<&Path>| {
            x.and_then(|x| crate::paths::final_path(x).ok())
                .is_some_and(|x| crate::paths::below(&dir, &x).is_some())
        };
        (!holds(data) && !holds(home)).then_some(dir)
    }

    fn all(&self) -> Vec<PathBuf> {
        self.work
            .iter()
            .chain(self.roots.iter())
            .chain(self.cards.iter())
            .cloned()
            .collect()
    }

    pub fn check(&self, path: &str, cwd: &Path) -> Result<PathBuf, Refused> {
        if path.trim().is_empty() || path.contains('\0') {
            return Err(Refused);
        }
        let joined = Self::joined(path, cwd);
        if Path::new(&joined)
            .file_name()
            .is_some_and(|n| sensitive_name(&n.to_string_lossy()))
        {
            return Err(Refused);
        }
        let real = crate::paths::inside(&self.all(), &joined).map_err(|_| Refused)?;
        let real = crate::paths::final_path(&real).map_err(|_| Refused)?;
        self.allowed(&real)?;
        Ok(real)
    }

    fn joined(path: &str, cwd: &Path) -> String {
        if Path::new(path).is_absolute() || path.starts_with(['/', '\\']) {
            path.to_string()
        } else {
            cwd.join(path).to_string_lossy().into_owned()
        }
    }

    fn missing(&self, path: &str) -> Result<(), Refused> {
        if path.contains('\0')
            || Path::new(path)
                .components()
                .any(|c| c == std::path::Component::ParentDir)
        {
            return Err(Refused);
        }
        let mut at = crate::paths::inside(&self.all(), path).map_err(|_| Refused)?;
        let mut gone = 0;
        loop {
            match std::fs::symlink_metadata(&at) {
                Ok(m) if m.is_dir() => break,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    let name = at.file_name().ok_or(Refused)?.to_str().ok_or(Refused)?;
                    if !plain_name(name) {
                        return Err(Refused);
                    }
                    gone += 1;
                    at.pop();
                }
                _ => return Err(Refused),
            }
        }
        if gone == 0 {
            return Err(Refused);
        }
        self.allowed(&crate::paths::final_path(&at).map_err(|_| Refused)?)
    }

    fn allowed(&self, real: &Path) -> Result<(), Refused> {
        let under = |root: &Path| crate::paths::below(root, real);
        let (rest, tools) = match self.work.as_deref().and_then(under) {
            Some(rest) => (rest, false),
            None => match self.cards.iter().find_map(|r| under(r)) {
                Some(rest) => (rest, true),
                None => {
                    if self.data.as_deref().is_some_and(|d| under(d).is_some()) {
                        return Err(Refused);
                    }
                    (
                        self.roots.iter().find_map(|r| under(r)).ok_or(Refused)?,
                        true,
                    )
                }
            },
        };
        let mut names: Vec<String> = rest
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        if tools && names.len() >= 2 && claude_dir(&names[0]) && tool_dir(&names[1]) {
            names.remove(0);
        }
        if names.iter().any(|n| sensitive_name(n)) {
            return Err(Refused);
        }
        Ok(())
    }

    fn draft(&self, path: &str) -> Result<(), Refused> {
        if path.contains('\0')
            || Path::new(path)
                .file_name()
                .is_some_and(|n| sensitive_name(&n.to_string_lossy()))
        {
            return Err(Refused);
        }
        let under = |real: &Path| {
            let rest = self
                .drafts
                .iter()
                .find_map(|d| crate::paths::below(d, real))
                .ok_or(Refused)?;
            let mut names = rest.components().map(|c| c.as_os_str().to_string_lossy());
            if rest.as_os_str().is_empty() || names.any(|n| sensitive_name(&n)) {
                return Err(Refused);
            }
            Ok(())
        };
        let real = crate::paths::inside(&self.drafts, path).map_err(|_| Refused)?;
        let real = crate::paths::final_path(&real).map_err(|_| Refused)?;
        under(&real)?;
        let (_, at, links) = open_file(&real).map_err(|_| Refused)?;
        if links != 1 {
            return Err(Refused);
        }
        under(&at)
    }

    pub fn over_data(&self, tool: &str, input: &serde_json::Value, cwd: &Path) -> bool {
        let Some(data) = &self.data else {
            return false;
        };
        let text = |key: &str| input.get(key).and_then(serde_json::Value::as_str);
        let key = match tool {
            "Read" => "file_path",
            "Grep" | "Glob" => "path",
            _ => return false,
        };
        let pattern = match tool {
            "Glob" => text("pattern"),
            "Grep" => text("glob"),
            _ => None,
        };
        if pattern.is_some_and(leaves) {
            return false;
        }
        let path = match input.get(key) {
            None | Some(serde_json::Value::Null) if tool != "Read" => {
                cwd.to_string_lossy().into_owned()
            }
            Some(serde_json::Value::String(p)) if !p.trim().is_empty() && !p.contains('\0') => {
                Self::joined(p, cwd)
            }
            _ => return false,
        };
        let above: Vec<PathBuf> = data.ancestors().map(Path::to_path_buf).collect();
        let Some(top) = above.last() else {
            return false;
        };
        crate::paths::inside(std::slice::from_ref(top), &path)
            .ok()
            .and_then(|p| crate::paths::final_path(&p).ok())
            .is_some_and(|at| crate::paths::below(&at, data).is_some())
    }

    pub fn places(&self, cwd: &Path) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = self.work.iter().chain(&self.roots).cloned().collect();
        let here = crate::paths::final_path(cwd).ok();
        if let Some(here) = here {
            for up in self.cards.iter().filter_map(|c| c.parent()) {
                if crate::paths::below(up, &here).is_some() {
                    out.push(up.to_path_buf());
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }

    pub fn open(&self, path: &str, cwd: &Path) -> Result<(File, PathBuf), Refused> {
        let real = self.check(path, cwd)?;
        let (file, at, links) = open_file(&real).map_err(|_| Refused)?;
        if links != 1 {
            return Err(Refused);
        }
        self.allowed(&at)?;
        Ok((file, at))
    }

    pub fn whole_folder(&self, dir: &Path) -> Result<(), Refused> {
        const MOST: usize = 20_000;
        let mut seen = 0usize;
        let mut stack = vec![dir.to_path_buf()];
        let in_data = |p: &Path| {
            let below = |r: &Path| crate::paths::below(r, p).is_some();
            !self.work.as_deref().is_some_and(below)
                && !self.cards.iter().any(|r| below(r))
                && self.data.as_deref().is_some_and(below)
        };
        let top = |d: &Path| {
            self.roots
                .iter()
                .chain(&self.cards)
                .any(|r| crate::paths::below(r, d).is_some_and(|x| x.as_os_str().is_empty()))
        };
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).map_err(|_| Refused)? {
                let e = e.map_err(|_| Refused)?;
                seen += 1;
                if seen > MOST {
                    return Err(Refused);
                }
                let kind = e.file_type().map_err(|_| Refused)?;
                let name = e.file_name().to_string_lossy().into_owned();
                if !kind.is_symlink() && name.eq_ignore_ascii_case(".git") {
                    continue;
                }
                if kind.is_dir() && claude_dir(&name) && top(&d) {
                    for c in std::fs::read_dir(e.path()).map_err(|_| Refused)? {
                        let c = c.map_err(|_| Refused)?;
                        seen += 1;
                        let kind = c.file_type().map_err(|_| Refused)?;
                        if !kind.is_dir() || !tool_dir(&c.file_name().to_string_lossy()) {
                            return Err(Refused);
                        }
                        stack.push(c.path());
                    }
                    continue;
                }
                if kind.is_symlink() || sensitive_name(&name) || in_data(&e.path()) {
                    return Err(Refused);
                }
                if kind.is_dir() {
                    stack.push(e.path());
                }
            }
        }
        Ok(())
    }

    fn card_parent(&self, path: &str, cwd: &Path) -> Option<Vec<PathBuf>> {
        let held = self.cards.iter().chain(&self.work);
        let parents: Vec<PathBuf> = self
            .cards
            .iter()
            .filter_map(|c| c.parent().map(Path::to_path_buf))
            .collect();
        let at = crate::paths::inside(&parents, &Self::joined(path, cwd)).ok()?;
        let at = crate::paths::final_path(&at).ok()?;
        let same = |a: &Path, b: &Path| {
            crate::paths::below(a, b).is_some_and(|x| x.as_os_str().is_empty())
        };
        parents.iter().find(|p| same(p, &at))?;
        let mut kids = Vec::new();
        for e in std::fs::read_dir(&at).ok()? {
            let e = e.ok()?;
            if !e.file_type().ok()?.is_dir() {
                return None;
            }
            let kid = e.path();
            held.clone().find(|c| same(c, &kid))?;
            kids.push(kid);
        }
        Some(kids)
    }

    pub fn tool(&self, tool: &str, input: &serde_json::Value, cwd: &Path) -> Result<(), Refused> {
        let text = |key: &str| match input.get(key) {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(serde_json::Value::String(s)) => Ok(Some(s.as_str())),
            Some(_) => Err(Refused),
        };
        match tool {
            "Read" => {
                let path = text("file_path")?.ok_or(Refused)?;
                if !Path::new(path).is_absolute() {
                    return Err(Refused);
                }
                match self.open(path, cwd) {
                    Ok(_) => Ok(()),
                    Err(Refused) => self.draft(path).or_else(|_| self.missing(path)),
                }
            }
            "Grep" | "Glob" => {
                let pattern = if tool == "Glob" {
                    Some(text("pattern")?.ok_or(Refused)?)
                } else {
                    text("glob")?
                };
                if pattern.is_some_and(leaves) {
                    return Err(Refused);
                }
                let path = match text("path")? {
                    Some(p) => p.to_string(),
                    None => cwd.to_string_lossy().into_owned(),
                };
                if let Some(kids) = self.card_parent(&path, cwd) {
                    return kids.iter().try_for_each(|k| self.whole_folder(k));
                }
                let real = self.check(&path, cwd)?;
                if real.is_dir() {
                    self.whole_folder(&real)
                } else {
                    self.open(&path, cwd).map(|_| ())
                }
            }
            _ => Err(Refused),
        }
    }
}

fn leaves(p: &str) -> bool {
    p.contains("..")
        || p.contains(':')
        || p.starts_with(['/', '\\', '~'])
        || p.contains("{/")
        || p.contains(",/")
}

#[cfg(windows)]
pub fn open_file(path: &Path) -> std::io::Result<(File, PathBuf, u32)> {
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, GetFileInformationByHandle,
        GetFinalPathNameByHandleW,
    };
    let file = File::open(path)?;
    let h = file.as_raw_handle();
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(h as _, &mut info) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut buf = vec![0u16; 32 * 1024];
    let n = unsafe { GetFinalPathNameByHandleW(h as _, buf.as_mut_ptr(), buf.len() as u32, 0) };
    if n == 0 || n as usize >= buf.len() || info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
        return Err(std::io::Error::other("not a file"));
    }
    let at = PathBuf::from(std::ffi::OsString::from_wide(&buf[..n as usize]));
    Ok((file, crate::paths::strip_verbatim(at), info.nNumberOfLinks))
}

#[cfg(not(windows))]
pub fn open_file(path: &Path) -> std::io::Result<(File, PathBuf, u32)> {
    use std::os::unix::fs::MetadataExt;
    if !std::fs::metadata(path)?.is_file() {
        return Err(std::io::Error::other("not a file"));
    }
    let file = File::open(path)?;
    let m = file.metadata()?;
    if !m.is_file() {
        return Err(std::io::Error::other("not a file"));
    }
    let at = std::fs::canonicalize(path)?;
    Ok((file, at, m.nlink() as u32))
}

#[cfg(test)]
mod tests;
