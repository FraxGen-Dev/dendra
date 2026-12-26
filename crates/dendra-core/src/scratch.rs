#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, Once};
use std::time::{Duration, SystemTime};

pub const PREFIX: &str = "dendra 시험 ";

const STALE: Duration = Duration::from_secs(60 * 60);

pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(name: &str) -> Scratch {
        static SWEEP: Once = Once::new();
        SWEEP.call_once(sweep);
        let dir = unique(&std::env::temp_dir(), name);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl std::ops::Deref for Scratch {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for Scratch {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        clean(&self.0);
    }
}

const ASCII_PREFIX: &str = "dendra-cc-";

pub fn ascii() -> Scratch {
    static N: AtomicUsize = AtomicUsize::new(0);
    let n = N.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("{ASCII_PREFIX}{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    Scratch(dir)
}

pub fn unique(base: &Path, name: &str) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    assert!(!name.contains(['\\', '/']), "{name}");
    let n = N.fetch_add(1, Ordering::SeqCst);
    let t = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    base.join(format!("{PREFIX}{name} {}-{t}-{n}", std::process::id()))
}

pub fn clean(dir: &Path) {
    if let Err(e) = remove(dir) {
        let msg = format!("시험 폴더를 지우지 못했다: {}: {e}", dir.display());
        if std::thread::panicking() {
            eprintln!("{msg}");
        } else {
            panic!("{msg}");
        }
    }
}

pub fn remove(dir: &Path) -> std::io::Result<()> {
    let mut last = None;
    for _ in 0..50 {
        match std::fs::remove_dir_all(dir) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => last = Some(e),
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(last.unwrap())
}

fn sweep() {
    let Ok(list) = std::fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    for e in list.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with(PREFIX) && !name.starts_with(ASCII_PREFIX) {
            continue;
        }
        let Ok(meta) = e.metadata() else { continue };
        let born = meta.created().or_else(|_| meta.modified());
        let old = born
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > STALE);
        if meta.is_dir() && old {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

type Seed = Vec<(PathBuf, Option<Vec<u8>>)>;

pub fn git_repo(
    dir: &Path,
    branch: Option<&str>,
    config: &[(&str, &str)],
    cli: &[&str],
    message: &str,
) {
    static SEEDS: Mutex<BTreeMap<String, Seed>> = Mutex::new(BTreeMap::new());
    let run = |args: &[&str]| {
        let mut c = Command::new("git");
        c.args(["-c", "commit.gpgsign=false"]);
        for kv in cli {
            c.args(["-c", kv]);
        }
        let out = c.args(args).current_dir(dir).output().unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    let mut files = Vec::new();
    snapshot(dir, Path::new(""), &mut files);
    let key = format!("{branch:?}{config:?}{cli:?}{message:?}{files:?}");
    let mut seeds = SEEDS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(seed) = seeds.get(&key) {
        let git = dir.join(".git");
        std::fs::create_dir(&git).unwrap();
        for (rel, body) in seed {
            match body {
                None => std::fs::create_dir(git.join(rel)).unwrap(),
                Some(b) => std::fs::write(git.join(rel), b).unwrap(),
            }
        }
        run(&["update-index", "-q", "--refresh"]);
        return;
    }
    match branch {
        Some(b) => run(&["init", "-q", "-b", b]),
        None => run(&["init", "-q"]),
    }
    let path = dir.join(".git").join("config");
    let mut text = std::fs::read_to_string(&path).unwrap();
    for (k, v) in config {
        let (section, name) = k.split_once('.').unwrap();
        text.push_str(&format!("[{section}]\n\t{name} = {v}\n"));
    }
    std::fs::write(&path, text).unwrap();
    run(&["add", "-A"]);
    run(&["commit", "-q", "-m", message]);
    let mut seed = Vec::new();
    snapshot(&dir.join(".git"), Path::new(""), &mut seed);
    seeds.insert(key, seed);
}

fn snapshot(root: &Path, rel: &Path, out: &mut Seed) {
    let mut list: Vec<_> = std::fs::read_dir(root.join(rel))
        .unwrap()
        .map(|e| e.unwrap())
        .collect();
    list.sort_by_key(|e| e.file_name());
    for e in list {
        let rel = rel.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            out.push((rel.clone(), None));
            snapshot(root, &rel, out);
        } else {
            let body = std::fs::read(e.path()).unwrap();
            out.push((rel, Some(body)));
        }
    }
}
