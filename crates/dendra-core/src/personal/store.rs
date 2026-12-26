//! ```text
//! personal\
//! ```

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use super::Kind;
use super::scan::{self, Reader};
use crate::t;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Active,
    Pending,
    Rejected,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Copied {
    pub id: String,
    pub agent: String,
    pub kind: Kind,
    pub title: String,
    pub source: String,
    pub hash: String,
    pub copied_at: String,
    pub status: Status,
    #[serde(default)]
    pub no: Option<u32>,
    #[serde(default)]
    pub decided_by: Option<String>,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hosting: Option<HostedRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostedRecord {
    pub path: String,
    pub blob: String,
}

/// `state.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    #[serde(default)]
    pub copies: Vec<Copied>,
    #[serde(default)]
    pub off: BTreeSet<String>,
    #[serde(default)]
    pub next_no: u32,
}

impl State {
    pub fn copy(&self, id: &str) -> Option<&Copied> {
        self.copies.iter().find(|c| c.id == id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub dir: PathBuf,
}

impl Place {
    pub fn in_data(data: &Path) -> Place {
        Place {
            dir: data.join("personal"),
        }
    }

    fn state_path(&self) -> PathBuf {
        self.dir.join("state.json")
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        rel.split('/').fold(self.dir.clone(), |p, s| p.join(s))
    }

    pub fn plugin_dir(&self) -> PathBuf {
        self.dir.join("plugin")
    }

    pub fn load(&self) -> Result<State, String> {
        let p = self.state_path();
        match std::fs::read_to_string(&p) {
            Ok(t) => serde_json::from_str(&t).map_err(|e| {
                t!(
                    "개인 설정 기록을 읽을 수 없습니다: {p}: {e}",
                    p = p.display(),
                    e = e
                )
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
            Err(e) => Err(t!(
                "개인 설정 기록을 읽을 수 없습니다: {p}: {e}",
                p = p.display(),
                e = e
            )),
        }
    }

    pub fn save(&self, st: &State) -> Result<(), String> {
        let text = serde_json::to_string_pretty(st).map_err(|e| e.to_string())?;
        write_atomic(&self.state_path(), text.as_bytes())
    }
}

pub fn write_synced(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut f = std::fs::File::create(path)?;
    f.write_all(bytes)?;
    f.sync_all()
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)
            .map_err(|e| t!("폴더를 만들 수 없습니다: {d}: {e}", d = d.display(), e = e))?;
    }
    let tmp = tmp_beside(path);
    write_synced(&tmp, bytes).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        t!(
            "파일을 쓸 수 없습니다: {tmp}: {e}",
            tmp = tmp.display(),
            e = e
        )
    })?;
    swap_in(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        t!(
            "파일을 바꿔 넣을 수 없습니다: {path}: {e}",
            path = path.display(),
            e = e
        )
    })
}

fn swap_in(tmp: &Path, path: &Path) -> std::io::Result<()> {
    let mut wait = 1;
    loop {
        match std::fs::rename(tmp, path) {
            Err(e)
                if cfg!(windows)
                    && e.kind() == std::io::ErrorKind::PermissionDenied
                    && wait <= 64 =>
            {
                std::thread::sleep(std::time::Duration::from_millis(wait));
                wait *= 2;
            }
            r => return r,
        }
    }
}

pub fn tmp_beside(path: &Path) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let mut s = path.as_os_str().to_os_string();
    s.push(format!(".dendra-{}-{n}.tmp", std::process::id()));
    PathBuf::from(s)
}

pub fn write_same(path: &Path, bytes: &[u8]) -> Result<(), String> {
    write_atomic(path, bytes).or_else(|e| {
        if std::fs::read(path).ok().as_deref() == Some(bytes) {
            Ok(())
        } else {
            Err(e)
        }
    })
}

pub fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    files_walk(dir, MAX_DEPTH, &mut out);
    out
}

pub const MAX_DEPTH: usize = 8;
pub const MAX_FILES: usize = 2000;

pub fn is_link(e: &std::fs::DirEntry) -> bool {
    e.file_type().map(|t| t.is_symlink()).unwrap_or(true)
}

fn files_walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<std::fs::DirEntry> = std::fs::read_dir(dir)
        .map(|rd| rd.flatten().filter(|e| !is_link(e)).collect())
        .unwrap_or_default();
    entries.sort_by_key(|e| e.path());
    for e in entries {
        if out.len() >= MAX_FILES {
            return;
        }
        let p = e.path();
        let Ok(t) = e.file_type() else { continue };
        let hidden = p
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with('.'));
        if t.is_dir() {
            if !hidden && depth > 0 {
                files_walk(&p, depth - 1, out);
            }
        } else if t.is_file() && !scan::never_open(&p) {
            out.push(p);
        }
    }
}

pub fn copy_dir(r: &mut Reader, from: &Path, to: &Path) -> Result<bool, String> {
    if to.exists() {
        std::fs::remove_dir_all(to).map_err(|e| {
            t!(
                "옛 복사본을 지울 수 없습니다: {to}: {e}",
                to = to.display(),
                e = e
            )
        })?;
    }
    let mut masked = false;
    for f in files_under(from) {
        let Ok(rel) = f.strip_prefix(from) else {
            continue;
        };
        let Some(bytes) = r.bytes(&f) else { continue };
        let bytes = match String::from_utf8(bytes) {
            Ok(t) => {
                let (m, a) = super::mask::text(&t);
                masked |= a;
                m.into_bytes()
            }
            Err(e) => e.into_bytes(),
        };
        write_atomic(&to.join(rel), &bytes)?;
    }
    Ok(masked)
}

pub fn move_path(from: &Path, to: &Path) -> Result<(), String> {
    if !from.exists() {
        return Ok(());
    }
    if let Some(d) = to.parent() {
        std::fs::create_dir_all(d)
            .map_err(|e| t!("폴더를 만들 수 없습니다: {d}: {e}", d = d.display(), e = e))?;
    }
    if to.exists() {
        if to.is_dir() {
            let _ = std::fs::remove_dir_all(to);
        } else {
            let _ = std::fs::remove_file(to);
        }
    }
    std::fs::rename(from, to).map_err(|e| {
        t!(
            "옮길 수 없습니다: {from} → {to}: {e}",
            from = from.display(),
            to = to.display(),
            e = e
        )
    })
}

pub fn file_safe(s: &str) -> String {
    let t: String = s
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let t = t.trim().trim_end_matches('.').to_string();
    let t: String = t.chars().take(40).collect();
    if t.is_empty() { t!("항목").into() } else { t }
}
