use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Peek<T> {
    Found(T),
    Missing,
    Unknown,
}

const SMALL: u64 = 4096;
const CONFIG: u64 = 1024 * 1024;
const PACKED: u64 = 4 * 1024 * 1024;

pub struct Repo {
    admin: PathBuf,
    common: PathBuf,
    oid_len: usize,
}

fn read(path: &Path, max: u64) -> Result<Option<String>, ()> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(()),
    };
    if !meta.is_file() {
        return Err(());
    }
    let mut text = String::new();
    let file = std::fs::File::open(path).map_err(|_| ())?;
    file.take(max + 1)
        .read_to_string(&mut text)
        .map_err(|_| ())?;
    if text.len() as u64 > max {
        return Err(());
    }
    Ok(Some(text))
}

fn one_line(text: &str) -> Option<&str> {
    let line = text.strip_suffix('\n')?;
    (!line.is_empty() && !line.chars().any(char::is_control)).then_some(line)
}

fn real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

fn plain_name(name: &str) -> bool {
    name.starts_with("refs/")
        && !name.contains("..")
        && !name.contains("@{")
        && name.split('/').all(|p| {
            let stem = p.split('.').next().unwrap_or(p).to_ascii_lowercase();
            let device = matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
                || ((stem.starts_with("com") || stem.starts_with("lpt")) && stem.len() == 4);
            !p.is_empty()
                && !device
                && !p.starts_with('.')
                && !p.ends_with('.')
                && !p.ends_with(".lock")
                && !p
                    .chars()
                    .any(|c| c.is_control() || " \\:~^?*[\"<>|".contains(c))
        })
}

impl Repo {
    pub fn open(dir: &Path) -> Option<Repo> {
        let dot = dir.join(".git");
        let meta = std::fs::symlink_metadata(&dot).ok()?;
        let admin = if meta.is_dir() {
            dot
        } else if meta.is_file() {
            let text = read(&dot, SMALL).ok()??;
            let to = one_line(&text)?.strip_prefix("gitdir: ")?;
            let admin = dir.join(to);
            real_dir(&admin).then_some(admin)?
        } else {
            return None;
        };
        let common = match read(&admin.join("commondir"), SMALL).ok()? {
            None => admin.clone(),
            Some(text) => {
                let common = admin.join(one_line(&text)?);
                real_dir(&common).then_some(common)?
            }
        };
        if !real_dir(&common.join("objects")) || !real_dir(&common.join("refs")) {
            return None;
        }
        let config = read(&common.join("config"), CONFIG).ok()??.to_lowercase();
        if config.contains("refstorage") {
            return None;
        }
        let oid_len = if config.contains("sha256") { 64 } else { 40 };
        Some(Repo {
            admin,
            common,
            oid_len,
        })
    }

    pub fn common(&self) -> &Path {
        &self.common
    }

    pub(super) fn oid(&self, s: &str) -> bool {
        s.len() == self.oid_len && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    }

    fn head_text(&self) -> Option<Result<String, String>> {
        let text = read(&self.admin.join("HEAD"), SMALL).ok()??;
        let line = one_line(&text)?;
        match line.strip_prefix("ref: ") {
            Some(name) => plain_name(name).then(|| Ok(name.to_string())),
            None => self.oid(line).then(|| Err(line.to_string())),
        }
    }

    fn lookup(&self, name: &str) -> Peek<String> {
        let loose = name.split('/').fold(self.common.clone(), |p, s| p.join(s));
        match std::fs::symlink_metadata(&loose) {
            Ok(m) if m.is_dir() => {}
            _ => match read(&loose, SMALL) {
                Ok(None) => {}
                Ok(Some(text)) => {
                    return match one_line(&text).filter(|l| self.oid(l)) {
                        Some(id) => Peek::Found(id.to_string()),
                        None => Peek::Unknown,
                    };
                }
                Err(()) => return Peek::Unknown,
            },
        }
        let text = match read(&self.common.join("packed-refs"), PACKED) {
            Ok(Some(t)) => t,
            Ok(None) => return Peek::Missing,
            Err(()) => return Peek::Unknown,
        };
        if !text.is_empty() && !text.ends_with('\n') {
            return Peek::Unknown;
        }
        let mut found = None;
        for (i, line) in text.split_terminator('\n').enumerate() {
            if (i == 0 && line.starts_with("# pack-refs with:"))
                || line.strip_prefix('^').is_some_and(|id| self.oid(id))
            {
                continue;
            }
            match line.split_once(' ') {
                Some((id, n)) if self.oid(id) && n.starts_with("refs/") && !n.contains('\r') => {
                    if n == name {
                        found = Some(id);
                    }
                }
                _ => return Peek::Unknown,
            }
        }
        match found {
            Some(id) => Peek::Found(id.to_string()),
            None => Peek::Missing,
        }
    }

    pub fn head_ref(&self) -> Peek<String> {
        match self.head_text() {
            Some(Ok(name)) => match self.lookup(&name) {
                Peek::Unknown => Peek::Unknown,
                _ => Peek::Found(name),
            },
            Some(Err(_)) => Peek::Missing,
            None => Peek::Unknown,
        }
    }

    pub fn head(&self) -> Peek<String> {
        match self.head_text() {
            Some(Ok(name)) => match self.lookup(&name) {
                Peek::Missing
                    if ["refs/HEAD", "refs/tags/HEAD", "refs/heads/HEAD"]
                        .iter()
                        .any(|n| self.lookup(n) != Peek::Missing) =>
                {
                    Peek::Unknown
                }
                other => other,
            },
            Some(Err(id)) => Peek::Found(id),
            None => Peek::Unknown,
        }
    }

    pub fn ref_id(&self, name: &str) -> Peek<String> {
        if (name.starts_with("refs/heads/") || name.starts_with("refs/remotes/"))
            && plain_name(name)
        {
            self.lookup(name)
        } else {
            Peek::Unknown
        }
    }
}

#[cfg(test)]
mod tests;
