use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::git::{self, Opts};
use crate::t;

pub const GIT_TIMEOUT: Duration = git::TIMEOUT;

pub const INDEX_NOT_RESTORED: &str = "스테이징(색인)을 처음대로 되돌리지 못했습니다";

pub fn commit_paths(root: &Path, paths: &[String], message: &str) -> Result<String, String> {
    commit_paths_as(root, paths, message, None)
}

pub fn commit_paths_as(
    root: &Path,
    paths: &[String],
    message: &str,
    author: Option<&str>,
) -> Result<String, String> {
    let name = author
        .map(super::git_name)
        .filter(|a| !a.is_empty())
        .map(|a| format!("user.name={a}"));
    if paths.is_empty() {
        return Err(t!("커밋할 파일이 없습니다.").into());
    }
    if !matches!(
        git::head_ref(root, &Opts::new(GIT_TIMEOUT).read_only()),
        Ok(Some(_))
    ) {
        return Err(
            t!("지식 저장소가 지금 작업 줄기에 있지 않아 저장(커밋)하지 않았습니다. 지식 저장소를 맡은 사람이 원래 줄기로 돌려놓은 뒤 다시 누르십시오. 같은 카드를 다음에 바꿀 때 함께 저장됩니다.")
                .into(),
        );
    }
    let lock = git::index_lock_path(root);
    let opts = || {
        let o = Opts::new(GIT_TIMEOUT);
        match &lock {
            Some(l) => o.index_lock(l),
            None => o,
        }
    };
    let lit: Vec<String> = paths.iter().map(|p| literal(p)).collect();
    let hooks = hooks_path_override(root)?;
    let pre: Vec<&str> = match &hooks {
        Some(h) => vec!["-c", h.as_str()],
        None => Vec::new(),
    };
    let mut ls = pre.clone();
    ls.extend(["ls-files", "--stage", "-z", "--"]);
    ls.extend(lit.iter().map(String::as_str));
    let before = git::text(root, &ls, &opts())?;

    let mut add = pre.clone();
    add.extend(["add", "--"]);
    add.extend(lit.iter().map(String::as_str));
    let mut commit = pre.clone();
    if let Some(n) = &name {
        commit.extend(["-c", n.as_str()]);
    }
    commit.extend(["commit", "--quiet", "--message", message, "--only", "--"]);
    commit.extend(lit.iter().map(String::as_str));
    let r = git::text(root, &add, &opts()).and_then(|_| git::text(root, &commit, &opts()));
    if let Err(e) = r {
        return Err(match restore_index(root, &pre, paths, &before, &opts) {
            Ok(()) => e,
            Err(r) => format!("{e} / {INDEX_NOT_RESTORED}: {r}"),
        });
    }
    let out = git::text(root, &["rev-parse", "--short", "HEAD"], &opts().read_only())?;
    Ok(out.trim().to_string())
}

pub fn hooks_path_override(root: &Path) -> Result<Option<String>, String> {
    let o = Opts::new(GIT_TIMEOUT).read_only();
    let got = git::run(root, &["config", "--get", "core.hooksPath"], &o)
        .map_err(|_| t!("git 설정(core.hooksPath)을 읽지 못했습니다.").to_string())?;
    let value = got.stdout_text();
    let value = value.trim();
    if !got.success || value.is_empty() {
        return Ok(None);
    }
    let common = git::text(root, &["rev-parse", "--git-common-dir"], &o)?;
    let common = root.join(common.trim());
    let real = crate::paths::final_path(&common).unwrap_or_else(|_| common.clone());
    let fallback = Some(format!(
        "core.hooksPath={}",
        real.join("hooks").to_string_lossy()
    ));
    let typed = git::run(
        root,
        &["config", "--type=path", "--get", "core.hooksPath"],
        &o,
    )
    .map_err(|_| t!("git 설정(core.hooksPath)을 읽지 못했습니다.").to_string())?;
    let target = typed.stdout_text();
    let target = target.trim().to_string();
    let target = if typed.success && !target.is_empty() {
        target
    } else if typed.code == Some(1) {
        match value.strip_prefix(":(optional)") {
            Some(raw) if !raw.starts_with('~') => raw.to_string(),
            _ => return Ok(None),
        }
    } else {
        return Ok(fallback);
    };
    let key = |p: &Path| -> Option<PathBuf> {
        let lex = lexical(p);
        let mut anc: &Path = &lex;
        let mut rest: Vec<std::ffi::OsString> = Vec::new();
        let f = loop {
            if let Ok(f) = crate::paths::final_path(anc) {
                break f;
            }
            rest.push(anc.file_name()?.to_owned());
            anc = anc.parent()?;
        };
        let mut out = f;
        for r in rest.iter().rev() {
            out.push(r);
        }
        Some(if cfg!(windows) {
            PathBuf::from(out.to_string_lossy().to_lowercase())
        } else {
            out
        })
    };
    let Some(hooks) = key(&root.join(&target)) else {
        return Ok(fallback);
    };
    let (Some(top), Some(admin)) = (key(root), key(&common)) else {
        return Ok(fallback);
    };
    if !hooks.starts_with(&top) || hooks.starts_with(&admin) {
        return Ok(None);
    }
    Ok(fallback)
}

fn lexical(p: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn literal(path: &str) -> String {
    format!(":(literal){path}")
}

fn zeroed(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut part = [0u8; 4096];
    loop {
        match f.read(&mut part) {
            Ok(0) => return true,
            Ok(n) if part[..n].iter().all(|b| *b == 0) => {}
            _ => return false,
        }
    }
}

pub fn repair_zeroed(root: &Path, since: std::time::SystemTime) -> Result<Vec<String>, String> {
    let list = git::text(
        root,
        &["ls-files", "-z"],
        &Opts::new(GIT_TIMEOUT).read_only(),
    )?;
    let mut fixed = Vec::new();
    let all: Vec<&str> = list.split('\0').filter(|p| !p.is_empty()).collect();
    let empty = crate::personal::spread::files(&all, |rel| {
        let path = root.join(rel);
        std::fs::symlink_metadata(&path)
            .is_ok_and(|m| m.is_file() && m.len() > 0 && m.modified().is_ok_and(|t| t >= since))
            && zeroed(&path)
    });
    for (rel, empty) in all.into_iter().zip(empty) {
        if !empty {
            continue;
        }
        let path = root.join(rel);
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        if bytes.iter().any(|b| *b != 0) {
            continue;
        }
        std::fs::remove_file(&path).map_err(|e| e.to_string())?;
        let spec = literal(rel);
        match git::text_in(root, &["checkout", "-q", "HEAD", "--", &spec]) {
            Ok(_) => fixed.push(rel.to_string()),
            Err(e) => {
                let _ = std::fs::write(&path, &bytes);
                return Err(e);
            }
        }
    }
    Ok(fixed)
}

fn restore_index<'a>(
    root: &Path,
    pre: &[&str],
    paths: &[String],
    before: &str,
    opts: &dyn Fn() -> Opts<'a>,
) -> Result<(), String> {
    let mut had: Vec<(String, String, String)> = Vec::new();
    for rec in before.split('\0').filter(|r| !r.is_empty()) {
        let Some((meta, path)) = rec.split_once('\t') else {
            continue;
        };
        let mut f = meta.split(' ');
        if let (Some(mode), Some(hash), Some("0")) = (f.next(), f.next(), f.next()) {
            had.push((mode.to_string(), hash.to_string(), path.to_string()));
        }
    }
    for p in paths {
        match had.iter().find(|(_, _, q)| q == p) {
            Some((mode, hash, _)) => {
                let info = format!("{mode},{hash},{p}");
                let mut args = pre.to_vec();
                args.extend(["update-index", "--add", "--cacheinfo", &info]);
                git::text(root, &args, &opts())?;
            }
            None => {
                let lit = literal(p);
                let mut args = pre.to_vec();
                args.extend(["rm", "--cached", "--quiet", "--ignore-unmatch", "--", &lit]);
                git::text(root, &args, &opts())?;
            }
        }
    }
    Ok(())
}
