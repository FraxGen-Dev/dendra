use dendra_core::t;
use std::path::{Path, PathBuf};

pub const FILES: &[&str] = &[
    "dendra.db",
    "dendra.db-wal",
    "dendra.db-shm",
    "dendra.db-journal",
    "dendrad.lock",
    "dendrad.sock",
    "daemon.log",
    "daemon.log.old",
    "daemon-start.lock",
    "permissions.jsonl",
];

pub const DIRS: &[&str] = &[
    "edge-profile",
    "transcripts",
    "session",
    "personal",
    "card-git",
];

pub const WORKTREES: &str = "worktrees";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Removed {
    pub kept: Vec<(PathBuf, String)>,
    pub failed: Vec<(PathBuf, String)>,
}

fn why_repo() -> &'static str {
    t!("git 저장소")
}

fn why_protected() -> &'static str {
    t!("지식 저장소")
}

fn why_unknown() -> &'static str {
    t!("Dendra가 만든 것이 아님")
}

pub fn is_data_dir(dir: &Path) -> bool {
    dendra_core::paths::db_path(dir).is_file()
}

fn looks_like_repo(dir: &Path) -> bool {
    std::fs::symlink_metadata(dir.join(".git")).is_ok()
        || (dir.join("HEAD").is_file() && dir.join("objects").is_dir() && dir.join("refs").is_dir())
}

fn same_name(a: &std::ffi::OsStr, b: &str) -> bool {
    if cfg!(windows) {
        a.to_str().is_some_and(|a| a.eq_ignore_ascii_case(b))
    } else {
        a == b
    }
}

fn is_link(meta: &std::fs::Metadata) -> bool {
    meta.file_type().is_symlink() || is_reparse(meta)
}

#[cfg(windows)]
fn is_reparse(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt as _;
    meta.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_reparse(_meta: &std::fs::Metadata) -> bool {
    false
}

fn remove_link(path: &Path) -> std::io::Result<()> {
    std::fs::remove_file(path).or_else(|_| std::fs::remove_dir(path))
}

struct Walk<'a> {
    protect: &'a [PathBuf],
    out: Removed,
}

impl Walk<'_> {
    fn keep(&mut self, path: PathBuf, why: &str) {
        self.out.kept.push((path, why.to_string()));
    }

    fn fail(&mut self, path: PathBuf, e: impl std::fmt::Display) {
        self.out.failed.push((path, e.to_string()));
    }

    fn protected(&self, path: &Path) -> bool {
        self.protect.iter().any(|p| p == path)
    }

    fn entries(&mut self, dir: &Path) -> Option<Vec<(PathBuf, std::fs::Metadata)>> {
        let rd = match std::fs::read_dir(dir) {
            Ok(r) => r,
            Err(e) => {
                self.fail(dir.to_path_buf(), e);
                return None;
            }
        };
        let mut v = Vec::new();
        for e in rd {
            let path = match e {
                Ok(e) => e.path(),
                Err(e) => {
                    self.fail(dir.to_path_buf(), e);
                    return None;
                }
            };
            match std::fs::symlink_metadata(&path) {
                Ok(m) => v.push((path, m)),
                Err(e) => {
                    self.fail(path, e);
                    return None;
                }
            }
        }
        Some(v)
    }

    fn clear(&mut self, dir: &Path) -> bool {
        let Some(entries) = self.entries(dir) else {
            return false;
        };
        let mut empty = true;
        for (path, meta) in entries {
            let r = if self.protected(&path) {
                self.keep(path, why_protected());
                empty = false;
                continue;
            } else if is_link(&meta) {
                remove_link(&path)
            } else if meta.is_dir() {
                if looks_like_repo(&path) {
                    self.keep(path, why_repo());
                    empty = false;
                    continue;
                }
                if !self.clear(&path) {
                    empty = false;
                    continue;
                }
                std::fs::remove_dir(&path)
            } else {
                std::fs::remove_file(&path)
            };
            if let Err(e) = r {
                self.fail(path, e);
                empty = false;
            }
        }
        empty
    }

    fn clear_worktrees(&mut self, dir: &Path) -> bool {
        let Some(entries) = self.entries(dir) else {
            return false;
        };
        let mut empty = true;
        for (path, meta) in entries {
            if self.protected(&path) {
                self.keep(path, why_protected());
                empty = false;
            } else if is_link(&meta) {
                if let Err(e) = remove_link(&path) {
                    self.fail(path, e);
                    empty = false;
                }
            } else if !meta.is_dir() {
                self.keep(path, why_unknown());
                empty = false;
            } else if std::fs::symlink_metadata(path.join(".git")).is_ok() {
                match own_worktree(&path) {
                    Some((main, admin)) => {
                        if let Err(why) = remove_worktree(&main, &admin, &path) {
                            self.keep(path, &why);
                            empty = false;
                        }
                    }
                    None => {
                        self.keep(path, why_repo());
                        empty = false;
                    }
                }
            } else if looks_like_repo(&path) {
                self.keep(path, why_repo());
                empty = false;
            } else if self.clear_worktrees(&path) {
                if let Err(e) = std::fs::remove_dir(&path) {
                    self.fail(path, e);
                    empty = false;
                }
            } else {
                empty = false;
            }
        }
        empty
    }
}

fn own_worktree(wt: &Path) -> Option<(PathBuf, PathBuf)> {
    let dot_git = wt.join(".git");
    if !std::fs::symlink_metadata(&dot_git).is_ok_and(|m| m.is_file()) {
        return None;
    }
    let text = std::fs::read_to_string(&dot_git).ok()?;
    let target = text.lines().next()?.strip_prefix("gitdir:")?.trim();
    let admin = wt.join(target);
    let admin = std::fs::canonicalize(&admin).ok()?;
    let parent = admin.parent()?;
    if !parent
        .file_name()
        .is_some_and(|n| same_name(n, "worktrees"))
    {
        return None;
    }
    let main = parent.parent()?.to_path_buf();
    let back = std::fs::read_to_string(admin.join("gitdir")).ok()?;
    let back = admin.join(back.trim());
    let same = match (
        std::fs::canonicalize(&back),
        std::fs::canonicalize(&dot_git),
    ) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    same.then_some((main, admin))
}

fn remove_worktree(main: &Path, admin: &Path, wt: &Path) -> Result<(), String> {
    let p = super::shown(wt);
    let (m, a) = (super::shown(main), super::shown(admin));
    match dendra_core::worktree::remove_checked(Path::new(&m), Path::new(&a), Path::new(&p), &p) {
        Ok(_) if !wt.exists() => Ok(()),
        Ok(_) => Err(t!("작업 폴더가 남았습니다").into()),
        Err(e) => Err(t!(
            "작업 폴더(git worktree)를 지우지 못해 남김. 커밋하지 않은 변경이 있으면 그렇습니다. {e}",
            e = e
        )),
    }
}

pub fn remove_data(dir: &Path, protect: &[PathBuf]) -> Result<Removed, String> {
    if !is_data_dir(dir) {
        return Err(t!(
            "Dendra 데이터 폴더가 아니라 지우지 않습니다(dendra.db 없음): {dir}",
            dir = dir.display()
        ));
    }
    let root = std::fs::canonicalize(dir).map_err(|e| {
        t!(
            "데이터 폴더를 열 수 없습니다: {dir}: {e}",
            dir = dir.display(),
            e = e
        )
    })?;
    let protect: Vec<PathBuf> = protect
        .iter()
        .filter_map(|p| std::fs::canonicalize(p).ok())
        .collect();
    let mut w = Walk {
        protect: &protect,
        out: Removed::default(),
    };
    if protect.iter().any(|p| p == &root) {
        w.keep(dir.to_path_buf(), why_protected());
        return Ok(w.out);
    }
    if looks_like_repo(&root) {
        w.keep(dir.to_path_buf(), why_repo());
        return Ok(w.out);
    }
    let Some(entries) = w.entries(&root) else {
        return Ok(w.out);
    };
    let mut empty = true;
    for (path, meta) in entries {
        let name = path.file_name().unwrap_or_default().to_os_string();
        let file = FILES.iter().any(|f| same_name(&name, f));
        let folder = DIRS.iter().any(|f| same_name(&name, f));
        let trees = same_name(&name, WORKTREES);
        let r = if w.protected(&path) {
            w.keep(path, why_protected());
            empty = false;
            continue;
        } else if !(file || folder || trees) {
            w.keep(path, why_unknown());
            empty = false;
            continue;
        } else if is_link(&meta) {
            remove_link(&path)
        } else if file && meta.is_file() {
            std::fs::remove_file(&path)
        } else if (folder || trees) && meta.is_dir() {
            if looks_like_repo(&path) {
                w.keep(path, why_repo());
                empty = false;
                continue;
            }
            let cleared = if trees {
                w.clear_worktrees(&path)
            } else {
                w.clear(&path)
            };
            if !cleared {
                empty = false;
                continue;
            }
            std::fs::remove_dir(&path)
        } else {
            w.keep(path, why_unknown());
            empty = false;
            continue;
        };
        if let Err(e) = r {
            w.fail(path, e);
            empty = false;
        }
    }
    if empty && let Err(e) = std::fs::remove_dir(&root) {
        w.fail(dir.to_path_buf(), e);
    }
    Ok(w.out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let n = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "dendra 시험 데이터 지우기 {name} {}-{n}",
                std::process::id()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            crate::scratch::clean(&self.0);
        }
    }

    fn native(s: &str) -> PathBuf {
        PathBuf::from(dendra_core::paths::native(s))
    }

    fn write(p: &Path, body: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }

    fn link_dir(target: &Path, link: &Path) {
        #[cfg(windows)]
        {
            let ok = Command::new("cmd")
                .arg("/c")
                .arg("mklink")
                .arg("/J")
                .arg(link)
                .arg(target)
                .output()
                .unwrap();
            assert!(ok.status.success(), "{ok:?}");
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
    }

    fn sorted(v: &[&str]) -> Vec<String> {
        let mut v: Vec<String> = v.iter().map(|s| s.to_string()).collect();
        v.sort();
        v
    }

    fn kept_names(r: &Removed) -> Vec<String> {
        let mut v: Vec<String> = r
            .kept
            .iter()
            .map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn dendra가_만든_것만_지우고_모르는_것과_저장소와_링크_너머는_남긴다() {
        let top = Scratch::new("만든 것만");
        let data = top.0.join(native(r"문서 폴더\Dendra 회사"));
        write(&dendra_core::paths::db_path(&data), "db");
        write(&data.join("dendra.db-wal"), "wal");
        write(&data.join("daemon.log"), "log");
        let old_log = if cfg!(windows) {
            "Daemon.Log.Old"
        } else {
            "daemon.log.old"
        };
        write(&data.join(old_log), "old");
        write(&data.join("permissions.jsonl"), "{}");
        write(&data.join(native(r"edge-profile\Default\Cookies")), "c");
        write(&data.join(native(r"transcripts\claude\가.jsonl")), "{}");
        write(&data.join(native(r"session\claude-settings.json")), "{}");
        write(&data.join(native(r"personal\state.json")), "{}");
        write(&data.join("내 문서.txt"), "x");
        write(&data.join(native(r"사진\가족.jpg")), "x");
        write(&data.join(native(r"저장소들\서비스 코드\.git\HEAD")), "ref");
        write(&data.join(native(r"daemon-start.lock\안의 것.txt")), "x");
        write(
            &data.join(native(r"transcripts\하위 모듈\.git")),
            "gitdir: ../../x/modules/y",
        );
        write(&data.join(native(r"personal\맨 저장소\HEAD")), "ref");
        std::fs::create_dir_all(data.join(native(r"personal\맨 저장소\objects"))).unwrap();
        std::fs::create_dir_all(data.join(native(r"personal\맨 저장소\refs"))).unwrap();
        let knowledge = data.join(native(r"session\회사 지식"));
        write(&knowledge.join("회사.md"), "# 회사");
        let outside = top.0.join("밖의 폴더");
        write(&outside.join("남아야 함.txt"), "x");
        link_dir(
            &outside,
            &data.join(native(r"edge-profile\밖으로 가는 링크")),
        );
        link_dir(&outside, &data.join("내 링크"));

        let r = remove_data(&data, std::slice::from_ref(&knowledge)).unwrap();
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert_eq!(
            kept_names(&r),
            sorted(&[
                "daemon-start.lock",
                "내 링크",
                "내 문서.txt",
                "맨 저장소",
                "사진",
                "저장소들",
                "하위 모듈",
                "회사 지식"
            ]),
            "{:?}",
            r.kept
        );
        for gone in [
            "dendra.db",
            "dendra.db-wal",
            "daemon.log",
            old_log,
            "permissions.jsonl",
            "edge-profile",
        ] {
            assert!(!data.join(gone).exists(), "{gone}");
        }
        assert!(!data.join(native(r"transcripts\claude")).exists());
        assert!(!data.join(native(r"session\claude-settings.json")).exists());
        assert!(!data.join(native(r"personal\state.json")).exists());
        assert!(data.join("내 문서.txt").is_file());
        assert!(data.join(native(r"사진\가족.jpg")).is_file());
        assert!(
            data.join(native(r"저장소들\서비스 코드\.git\HEAD"))
                .is_file()
        );
        assert!(
            data.join(native(r"daemon-start.lock\안의 것.txt"))
                .is_file()
        );
        assert!(data.join(native(r"transcripts\하위 모듈\.git")).is_file());
        assert!(data.join(native(r"personal\맨 저장소\HEAD")).is_file());
        assert!(knowledge.join("회사.md").is_file());
        assert!(outside.join("남아야 함.txt").is_file());
        assert!(data.join("내 링크").exists());
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let o = Command::new("git")
            .args([
                "-c",
                "user.name=시험",
                "-c",
                "user.email=t@example.invalid",
                "-c",
                "core.longpaths=true",
            ])
            .args(args)
            .current_dir(dir)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .output()
            .unwrap();
        assert!(o.status.success(), "git {args:?}: {o:?}");
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    #[test]
    fn 카드별_작업_폴더는_본_저장소에서_지우고_변경이_있거나_남의_것이면_남긴다() {
        let top = Scratch::new("작업 폴더 %i !x! (1)");
        let main = top.0.join("본 저장소 & 한글");
        std::fs::create_dir_all(&main).unwrap();
        git(&main, &["init", "-q"]);
        git(&main, &["commit", "-q", "--allow-empty", "-m", "처음"]);
        let data = top.0.join("데이터");
        write(&dendra_core::paths::db_path(&data), "db");
        let clean = data.join(native(r"worktrees\웹\12-로그인"));
        let dirty = data.join(native(r"worktrees\웹\13-결제"));
        std::fs::create_dir_all(clean.parent().unwrap()).unwrap();
        for (wt, b) in [(&clean, "card/12"), (&dirty, "card/13")] {
            git(
                &main,
                &["worktree", "add", "-q", "-b", b, &wt.to_string_lossy()],
            );
        }
        write(&dirty.join("커밋 안 함.txt"), "x");
        let other = data.join(native(r"worktrees\웹\남의 것"));
        write(
            &other.join(".git"),
            &format!("gitdir: {}", main.join(".git").display()),
        );

        let r = remove_data(&data, &[]).unwrap();
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert_eq!(
            kept_names(&r),
            sorted(&["13-결제", "남의 것"]),
            "{:?}",
            r.kept
        );
        assert!(!clean.exists());
        assert!(dirty.join("커밋 안 함.txt").is_file());
        assert!(other.join(".git").is_file());
        assert!(!dendra_core::paths::db_path(&data).exists());
        let list = git(&main, &["worktree", "list", "--porcelain"]);
        assert!(!list.contains("12-로그인"), "{list}");
        assert!(list.contains("13-결제"), "{list}");
        assert!(main.join(native(r".git\worktrees\13-결제")).is_dir());
        assert!(!main.join(native(r".git\worktrees\12-로그인")).exists());
        git(
            &main,
            &["worktree", "remove", "--force", &dirty.to_string_lossy()],
        );
    }

    #[test]
    fn 남길_것이_없으면_폴더까지_지운다() {
        let top = Scratch::new("비움");
        let data = top.0.join("Dendra");
        std::fs::create_dir_all(data.join("edge-profile")).unwrap();
        std::fs::create_dir_all(data.join(native(r"worktrees\웹"))).unwrap();
        write(&dendra_core::paths::db_path(&data), "db");
        write(&data.join("dendrad.lock"), "");
        let r = remove_data(&data, &[top.0.join("없는 지식 저장소")]).unwrap();
        assert_eq!(r, Removed::default());
        assert!(!data.exists());
        assert!(top.0.is_dir());
    }

    #[test]
    fn dendra_데이터_폴더가_아니거나_저장소_자체면_지우지_않는다() {
        let top = Scratch::new("아님");
        let dir = top.0.clone();
        write(&dir.join("daemon.log"), "x");
        let err = remove_data(&dir, &[]).unwrap_err();
        assert!(err.contains("dendra.db"), "{err}");
        assert!(dir.join("daemon.log").is_file());
        write(&dendra_core::paths::db_path(&dir), "db");
        let r = remove_data(&dir, std::slice::from_ref(&dir)).unwrap();
        assert_eq!(r.kept, vec![(dir.clone(), why_protected().to_string())]);
        for repo in [&[".git"][..], &["HEAD", "objects", "refs"]] {
            for p in repo {
                if *p == "HEAD" {
                    write(&dir.join(p), "ref");
                } else {
                    std::fs::create_dir_all(dir.join(p)).unwrap();
                }
            }
            let r = remove_data(&dir, &[]).unwrap();
            assert_eq!(
                r.kept,
                vec![(dir.clone(), why_repo().to_string())],
                "{repo:?}"
            );
            assert!(dir.join("daemon.log").is_file());
            for p in repo {
                let q = dir.join(p);
                if q.is_dir() {
                    std::fs::remove_dir_all(&q).unwrap();
                } else {
                    std::fs::remove_file(&q).unwrap();
                }
            }
        }
    }
}
