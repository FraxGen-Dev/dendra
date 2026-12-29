use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::SystemTime;

use super::peek::{Peek, Repo};
use super::{Fail, Opts, Out, peeking, run};

const ONE: usize = 256 * 1024;
const ALL: usize = 8 * 1024 * 1024;

type Born = (u64, u64, SystemTime);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Key {
    common: std::path::PathBuf,
    objects: Born,
    plain: bool,
    args: Vec<String>,
}

#[derive(Default)]
struct Kept {
    answers: HashMap<Key, (i32, Vec<u8>)>,
    order: VecDeque<Key>,
    bytes: usize,
}

fn size(k: &Key, v: &[u8]) -> usize {
    k.common.as_os_str().len() + k.args.iter().map(String::len).sum::<usize>() + v.len()
}

impl Kept {
    fn put(&mut self, key: Key, code: i32, answer: Vec<u8>) {
        if answer.len() > ONE || self.answers.contains_key(&key) {
            return;
        }
        self.bytes += size(&key, &answer);
        self.order.push_back(key.clone());
        self.answers.insert(key, (code, answer));
        while self.bytes > ALL {
            let Some(old) = self.order.pop_front() else {
                break;
            };
            if let Some((_, v)) = self.answers.remove(&old) {
                self.bytes -= size(&old, &v);
            }
        }
    }
}

fn kept() -> MutexGuard<'static, Kept> {
    static KEPT: std::sync::OnceLock<Mutex<Kept>> = std::sync::OnceLock::new();
    KEPT.get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn born(dir: &Path) -> Option<Born> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, GetFileInformationByHandle,
        };
        let f = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(dir)
            .ok()?;
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { GetFileInformationByHandle(f.as_raw_handle() as _, &mut info) } == 0 {
            return None;
        }
        let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
        let born = f.metadata().ok()?.created().ok()?;
        Some((u64::from(info.dwVolumeSerialNumber), index, born))
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let m = std::fs::metadata(dir).ok()?;
        Some((m.dev(), m.ino(), m.created().ok()?))
    }
}

fn absent(path: &Path) -> bool {
    matches!(std::fs::symlink_metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

pub(super) fn settled(common: &Path, opts: &Opts<'_>, plain: bool) -> bool {
    let set = |k: &str| std::env::var_os(k).is_some() || opts.env.iter().any(|(n, _)| n == k);
    if ["GIT_REPLACE_REF_BASE", "GIT_GRAFT_FILE", "GIT_SHALLOW_FILE"]
        .iter()
        .any(|k| set(k))
        || !absent(&common.join("info").join("grafts"))
        || !absent(&common.join("shallow"))
    {
        return false;
    }
    if plain {
        return true;
    }
    let replace = common.join("refs").join("replace");
    let none =
        absent(&replace) || std::fs::read_dir(&replace).is_ok_and(|mut d| d.next().is_none());
    let packed = common.join("packed-refs");
    none && (absent(&packed)
        || std::fs::metadata(&packed).is_ok_and(|m| m.len() <= 4 * 1024 * 1024)
            && std::fs::read_to_string(&packed).is_ok_and(|t| !t.contains("refs/replace/")))
}

fn question(repo: &Repo, args: &[&str]) -> Option<Vec<String>> {
    let id = |name: &str| -> Option<String> {
        let found = if repo.oid(name) {
            return Some(name.to_string());
        } else if name == "HEAD" {
            repo.head()
        } else {
            repo.ref_id(name)
        };
        match found {
            Peek::Found(id) => Some(id),
            _ => None,
        }
    };
    let mut out: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    match args {
        ["rev-parse", "--verify", "--quiet", spec]
        | ["rev-parse", "--verify", "--quiet", "--end-of-options", spec] => {
            let name = spec.strip_suffix("^{commit}")?;
            *out.last_mut()? = format!("{}^{{commit}}", id(name)?);
        }
        ["ls-tree", rest @ ..] => {
            let at = rest.iter().position(|a| !a.starts_with('-'))?;
            let known = ["-d", "-r", "-z", "-l", "--name-only", "--full-tree"];
            if !rest[..at].iter().all(|a| known.contains(a)) {
                return None;
            }
            out[at + 1] = id(rest[at])?;
        }
        ["merge-base", "--is-ancestor", a, b] => {
            out[2] = id(a)?;
            out[3] = id(b)?;
        }
        ["rev-list", "--count", a, "--not", b, "--"] => {
            out[2] = id(a)?;
            out[4] = id(b)?;
        }
        _ => return None,
    }
    Some(out)
}

fn keyed(dir: &Path, args: &[&str], opts: &Opts<'_>) -> Option<(Key, Vec<String>)> {
    let asks = ["rev-parse", "ls-tree", "merge-base", "rev-list"];
    if opts.max_stdout.is_some() || !args.first().is_some_and(|a| asks.contains(a)) {
        return None;
    }
    let repo = peeking(dir, opts)?;
    let plain = std::env::var_os("GIT_NO_REPLACE_OBJECTS").is_some()
        || opts.env.iter().any(|(n, _)| n == "GIT_NO_REPLACE_OBJECTS");
    if !settled(repo.common(), opts, plain) {
        return None;
    }
    let args = question(&repo, args)?;
    let key = Key {
        common: crate::paths::final_path(repo.common()).ok()?,
        objects: born(&repo.common().join("objects"))?,
        plain,
        args: args.clone(),
    };
    Some((key, args))
}

pub fn run_kept(dir: &Path, args: &[&str], opts: &Opts<'_>) -> Result<Out, Fail> {
    let Some((key, asked)) = keyed(dir, args, opts) else {
        return run(dir, args, opts);
    };
    if let Some((code, stdout)) = kept().answers.get(&key).cloned() {
        return Ok(Out {
            success: code == 0,
            code: Some(code),
            stdout,
            stderr: Vec::new(),
            cut: false,
        });
    }
    let asked: Vec<&str> = asked.iter().map(String::as_str).collect();
    let out = run(dir, &asked, opts)?;
    let no = out.code == Some(1) && asked.first() == Some(&"merge-base");
    if (out.success || no) && !out.cut {
        kept().put(key, i32::from(no), out.stdout.clone());
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
