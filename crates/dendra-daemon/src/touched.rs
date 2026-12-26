use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use dendra_core::git as dgit;
use dendra_core::paths;
use dendra_core::store::TouchedFile;

pub const GIT_BUDGET: Duration = Duration::from_secs(10);

#[derive(Debug)]
pub struct GitSnapshot {
    top: PathBuf,
    head: Option<String>,
    entries: HashMap<String, Entry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    status: String,
    stamp: Option<(u64, SystemTime)>,
}

impl GitSnapshot {
    pub fn take(cwd: &Path) -> Option<Self> {
        Self::take_within(cwd, GIT_BUDGET)
    }

    fn take_within(cwd: &Path, budget: Duration) -> Option<Self> {
        let deadline = Instant::now() + budget;
        let top = git(cwd, &["rev-parse", "--show-toplevel"], deadline)?;
        let top = String::from_utf8(top).ok()?;
        let top = paths::final_path(Path::new(top.trim())).ok()?;
        let head =
            dgit::peek_head(&top, &dgit::Opts::until(deadline).read_only()).unwrap_or_else(|| {
                git(
                    &top,
                    &["rev-parse", "--verify", "--quiet", "HEAD"],
                    deadline,
                )
                .and_then(|o| String::from_utf8(o).ok())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
            });
        let out = git(
            &top,
            &[
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=all",
                "--no-renames",
            ],
            deadline,
        )?;
        let mut entries = HashMap::new();
        let mut dirs = HashMap::new();
        for rec in out.split(|b| *b == 0) {
            if rec.len() < 4 || rec[2] != b' ' {
                continue;
            }
            let status = String::from_utf8_lossy(&rec[..2]).into_owned();
            let path = String::from_utf8_lossy(&rec[3..]).into_owned();
            let stamp = stamp(&top, &path, &mut dirs);
            entries.insert(path, Entry { status, stamp });
        }
        Some(GitSnapshot { top, head, entries })
    }

    pub fn changed(&self, after: &GitSnapshot) -> Option<Vec<PathBuf>> {
        let deadline = Instant::now() + GIT_BUDGET;
        if self.top != after.top {
            return Some(
                self.entries
                    .keys()
                    .map(|p| self.top.join(p))
                    .chain(after.entries.keys().map(|p| after.top.join(p)))
                    .collect(),
            );
        }
        let mut rel: BTreeSet<String> = BTreeSet::new();
        for (p, e) in &self.entries {
            if after.entries.get(p) != Some(e) {
                rel.insert(p.clone());
            }
        }
        for p in after.entries.keys() {
            if !self.entries.contains_key(p) {
                rel.insert(p.clone());
            }
        }
        if self.head != after.head
            && let Some(b) = &after.head
        {
            let out = match &self.head {
                Some(a) => git(
                    &after.top,
                    &["diff", "--name-only", "-z", "--no-renames", a, b],
                    deadline,
                ),
                None => git(
                    &after.top,
                    &["ls-tree", "-r", "--name-only", "-z", b],
                    deadline,
                ),
            }?;
            for p in out.split(|c| *c == 0) {
                if !p.is_empty() {
                    rel.insert(String::from_utf8_lossy(p).into_owned());
                }
            }
        }
        Some(rel.into_iter().map(|p| after.top.join(p)).collect())
    }
}

pub fn merge(cwd: &Path, tool: &[String], git: &[PathBuf]) -> Vec<TouchedFile> {
    let base = normalize(cwd);
    let mut map: BTreeMap<String, TouchedFile> = BTreeMap::new();
    let sources = tool
        .iter()
        .map(|p| (PathBuf::from(p), true))
        .chain(git.iter().map(|p| (p.clone(), false)));
    for (p, by_tool) in sources {
        let abs = if p.is_absolute() { p } else { cwd.join(p) };
        let n = normalize(&abs);
        let shown = relative(&n, &base).unwrap_or_else(|| n.clone());
        let e = map.entry(key(&n)).or_insert_with(|| TouchedFile {
            path: shown.to_string_lossy().into_owned(),
            tool: false,
            git: false,
        });
        if by_tool {
            e.tool = true;
        } else {
            e.git = true;
        }
    }
    let mut files: Vec<TouchedFile> = map.into_values().collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    files
}

fn normalize(p: &Path) -> PathBuf {
    let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    paths::on_this_pc(&abs).unwrap_or(abs)
}

fn key(p: &Path) -> String {
    let s = p.to_string_lossy();
    if cfg!(windows) {
        s.to_lowercase()
    } else {
        s.into_owned()
    }
}

fn relative(p: &Path, base: &Path) -> Option<PathBuf> {
    let mut pc = p.components();
    for b in base.components() {
        let c = pc.next()?;
        let same = if cfg!(windows) {
            c.as_os_str().to_string_lossy().to_lowercase()
                == b.as_os_str().to_string_lossy().to_lowercase()
        } else {
            c == b
        };
        if !same {
            return None;
        }
    }
    let rest: PathBuf = pc.collect();
    (!rest.as_os_str().is_empty()).then_some(rest)
}

fn stamp(
    top: &Path,
    rel: &str,
    dirs: &mut HashMap<String, Option<PathBuf>>,
) -> Option<(u64, SystemTime)> {
    let (dir, name) = rel.rsplit_once('/').unwrap_or(("", rel));
    let dir = match dirs.get(dir) {
        Some(d) => d.clone(),
        None => {
            let d = paths::inside(&[top.to_path_buf()], dir).ok();
            dirs.insert(dir.to_string(), d.clone());
            d
        }
    }?;
    let m = std::fs::symlink_metadata(dir.join(name)).ok()?;
    Some((m.len(), m.modified().ok()?))
}

fn git(dir: &Path, args: &[&str], deadline: Instant) -> Option<Vec<u8>> {
    match dgit::run(dir, args, &dgit::Opts::until(deadline).read_only()) {
        Ok(o) if o.success => Some(o.stdout),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn 네트워크_경로는_열지_않는다() {
        let root = temp("네트워크 경로");
        let at = std::time::Instant::now();
        let far = r"\\192.0.2.1\공유\실린 글.txt";
        let files = merge(&root, &[far.to_string(), far.replace('\\', "/")], &[]);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, far);
        assert!(at.elapsed() < std::time::Duration::from_secs(2));
    }
    use std::process::{Command, Stdio};

    fn temp(name: &str) -> crate::scratch::Scratch {
        crate::scratch::Scratch::new(name)
    }

    fn run_git(dir: &Path, args: &[&str]) {
        let st = Command::new("git")
            .args(["-c", "user.name=시험", "-c", "user.email=t@example.com"])
            .args(["-c", "core.autocrlf=false", "-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(dir)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(st.success(), "git {args:?}");
    }

    fn has_git() -> bool {
        Command::new("git")
            .arg("--version")
            .stdout(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    fn write(p: &Path, s: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, s).unwrap();
    }

    #[test]
    fn 턴_앞뒤_git_상태로_바뀐_파일을_찾는다() {
        if !has_git() {
            eprintln!("건너뜀: git이 없다");
            return;
        }
        let root = temp("건드린 파일");
        let repo = root.join("저장소 가");
        let cwd = repo.join(r"서비스 나");
        write(&cwd.join("기존 파일.txt"), "원래\n");
        write(&cwd.join("고쳐 둔 파일.txt"), "원래\n");
        write(&cwd.join("지울 파일.txt"), "원래\n");
        write(&cwd.join("커밋할 파일.txt"), "원래\n");
        write(&repo.join("밖의 파일.txt"), "원래\n");
        run_git(&repo, &["init", "-q"]);
        run_git(&repo, &["add", "-A"]);
        run_git(&repo, &["commit", "-q", "-m", "처음"]);
        write(&cwd.join("고쳐 둔 파일.txt"), "턴 앞에 고침\n");
        write(&cwd.join("손대지 않는 새 파일.txt"), "그대로\n");
        write(&cwd.join("손대지 않는 고친 파일.txt"), "그대로\n");

        let before = GitSnapshot::take(&cwd).expect("git 저장소");
        std::thread::sleep(std::time::Duration::from_millis(20));

        write(
            &cwd.join(dendra_core::paths::native(r"메모\새 파일.txt")),
            "사과\n",
        );
        write(&cwd.join("고쳐 둔 파일.txt"), "턴이 또 고침\n");
        std::fs::remove_file(cwd.join("지울 파일.txt")).unwrap();
        write(&repo.join("밖의 파일.txt"), "바뀜\n");
        write(&cwd.join("커밋할 파일.txt"), "커밋됨\n");
        run_git(&repo, &["commit", "-q", "-am", "턴 안의 커밋"]);
        write(&cwd.join("고쳐 둔 파일.txt"), "커밋 뒤 또 고침\n");

        let after = GitSnapshot::take(&cwd).unwrap();
        let changed = before.changed(&after).unwrap();
        let files = merge(&cwd, &[], &changed);
        let got: Vec<(&str, bool, bool)> = files
            .iter()
            .map(|f| (f.path.as_str(), f.tool, f.git))
            .collect();
        let outside = normalize(&repo.join("밖의 파일.txt"));
        let outside = outside.to_str().unwrap();
        let memo = dendra_core::paths::native(r"메모\새 파일.txt");
        let mut want = vec![
            ("고쳐 둔 파일.txt", false, true),
            (memo.as_str(), false, true),
            ("지울 파일.txt", false, true),
            ("커밋할 파일.txt", false, true),
            (outside, false, true),
        ];
        want.sort();
        assert_eq!(got, want);

        let again = GitSnapshot::take(&cwd).unwrap();
        assert!(after.changed(&again).unwrap().is_empty());

        assert!(GitSnapshot::take_within(&cwd, GIT_BUDGET).is_some());

        let plain = root.join("깃 없는 폴더");
        std::fs::create_dir_all(&plain).unwrap();
        assert!(GitSnapshot::take(&plain).is_none());
    }

    #[test]
    fn 같은_저장소의_worktree_둘은_서로의_변경을_보지_않는다() {
        if !has_git() {
            eprintln!("건너뜀: git이 없다");
            return;
        }
        use dendra_core::worktree::{self, Target};
        let root = temp("worktree 둘");
        let repo = root.join(dendra_core::paths::native(r"코드 저장소\결제 서비스"));
        write(
            &repo.join(dendra_core::paths::native(r"소스\결제.txt")),
            "처음\n",
        );
        run_git(&repo, &["init", "-q", "-b", "main"]);
        run_git(&repo, &["add", "-A"]);
        run_git(&repo, &["commit", "-q", "-m", "처음"]);
        let wts = root.join(dendra_core::paths::native(r"데이터 폴더\worktrees"));
        let mk = |n: u32, title: &str| {
            let t = Target {
                repo: repo.clone(),
                path: worktree::folder(&wts, "결제", n, title),
                branch: worktree::branch_name(n, title),
                base: "refs/heads/main".into(),
            };
            worktree::ensure(&t, false).unwrap();
            normalize(&t.path)
        };
        let a = mk(1, "가 카드");
        let b = mk(2, "나 카드");
        let before_a = GitSnapshot::take(&a).unwrap();
        let before_b = GitSnapshot::take(&b).unwrap();
        let before_main = GitSnapshot::take(&repo).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));

        std::thread::scope(|sc| {
            sc.spawn(|| {
                for i in 0..20 {
                    write(
                        &a.join(dendra_core::paths::native(r"소스\결제.txt")),
                        &format!("가 {i}\n"),
                    );
                    write(
                        &a.join(dendra_core::paths::native(&format!(r"가 메모\{i}.txt"))),
                        "가\n",
                    );
                }
                run_git(&a, &["add", "-A"]);
                run_git(&a, &["commit", "-q", "-m", "가의 커밋"]);
                write(&a.join("가 커밋 뒤.txt"), "가\n");
            });
            sc.spawn(|| {
                for i in 0..20 {
                    write(
                        &b.join(dendra_core::paths::native(r"소스\결제.txt")),
                        &format!("나 {i}\n"),
                    );
                    write(
                        &b.join(dendra_core::paths::native(&format!(r"나 메모\{i}.txt"))),
                        "나\n",
                    );
                }
            });
        });
        write(&repo.join("사람 메모.txt"), "사람\n");

        let files = |before: &GitSnapshot, cwd: &Path| {
            let after = GitSnapshot::take(cwd).unwrap();
            merge(cwd, &[], &before.changed(&after).unwrap())
                .into_iter()
                .map(|f| f.path)
                .collect::<Vec<_>>()
        };
        let fa = files(&before_a, &a);
        let fb = files(&before_b, &b);
        let fm = files(&before_main, &repo);
        let mut want_a: Vec<String> = (0..20)
            .map(|i| dendra_core::paths::native(&format!(r"가 메모\{i}.txt")))
            .collect();
        want_a.push("가 커밋 뒤.txt".into());
        want_a.push(dendra_core::paths::native(r"소스\결제.txt"));
        want_a.sort();
        let mut want_b: Vec<String> = (0..20)
            .map(|i| dendra_core::paths::native(&format!(r"나 메모\{i}.txt")))
            .collect();
        want_b.push(dendra_core::paths::native(r"소스\결제.txt"));
        want_b.sort();
        assert_eq!(fa, want_a);
        assert_eq!(fb, want_b);
        assert_eq!(fm, ["사람 메모.txt"]);
        assert_eq!(
            std::fs::read_to_string(a.join(dendra_core::paths::native(r"소스\결제.txt"))).unwrap(),
            "가 19\n"
        );
        assert_eq!(
            std::fs::read_to_string(b.join(dendra_core::paths::native(r"소스\결제.txt"))).unwrap(),
            "나 19\n"
        );
        assert_eq!(
            std::fs::read_to_string(repo.join(dendra_core::paths::native(r"소스\결제.txt")))
                .unwrap(),
            "처음\n"
        );
    }

    #[test]
    fn 커밋이_없던_저장소에서_턴이_처음_커밋하면_그_파일을_넣는다() {
        if !has_git() {
            eprintln!("건너뜀: git이 없다");
            return;
        }
        let root = temp("첫 커밋");
        run_git(&root, &["init", "-q"]);
        let before = GitSnapshot::take(&root).unwrap();
        write(&root.join("첫 파일.txt"), "가\n");
        run_git(&root, &["add", "-A"]);
        run_git(&root, &["commit", "-q", "-m", "첫"]);
        let after = GitSnapshot::take(&root).unwrap();
        let files = merge(&root, &[], &before.changed(&after).unwrap());
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "첫 파일.txt");
    }

    #[cfg(windows)]
    #[test]
    fn 도구_경로와_git_경로를_같은_꼴로_맞춘다() {
        let root = temp("경로 맞추기");
        let cwd = root.join(dendra_core::paths::native(r"작업 폴더\서비스 가"));
        write(
            &cwd.join(dendra_core::paths::native(r"메모\새 파일.txt")),
            "사과\n",
        );
        write(&cwd.join("가.txt"), "가\n");
        let outside = root.join(dendra_core::paths::native(r"밖의 폴더\나.txt"));
        write(&outside, "나\n");
        let cwd_s = cwd.to_str().unwrap();
        let tool = vec![
            format!(r"{cwd_s}\메모\새 파일.txt"),
            format!(r"{}/메모/../메모/새 파일.TXT", cwd_s.to_uppercase()),
            "가.txt".to_string(),
            format!(r"{cwd_s}\없는 폴더\지운 파일.txt"),
            outside.to_str().unwrap().to_string(),
        ];
        let git = vec![cwd.join("메모/새 파일.txt"), cwd.join("git만 본 파일.txt")];
        let files = merge(&cwd, &tool, &git);
        let got: Vec<(&str, bool, bool)> = files
            .iter()
            .map(|f| (f.path.as_str(), f.tool, f.git))
            .collect();
        let outside = normalize(&outside);
        let mut want = vec![
            ("git만 본 파일.txt", false, true),
            ("가.txt", true, false),
            (r"메모\새 파일.txt", true, true),
            (r"없는 폴더\지운 파일.txt", true, false),
            (outside.to_str().unwrap(), true, false),
        ];
        want.sort();
        assert_eq!(got, want);
    }

    #[cfg(unix)]
    #[test]
    fn 도구_경로와_git_경로를_같은_꼴로_맞춘다_unix() {
        let root = temp("경로 맞추기");
        let cwd = root.join("작업 폴더/서비스 가");
        write(&cwd.join("메모/새 파일.txt"), "사과\n");
        write(&cwd.join("가.txt"), "가\n");
        let outside = root.join("밖의 폴더/나.txt");
        write(&outside, "나\n");
        let cwd_s = cwd.to_str().unwrap();
        let tool = vec![
            format!("{cwd_s}/메모/새 파일.txt"),
            format!("{cwd_s}/메모/../메모//새 파일.txt"),
            "가.txt".to_string(),
            format!("{cwd_s}/메모/새 파일.TXT"),
            format!("{cwd_s}/없는 폴더/지운 파일.txt"),
            outside.to_str().unwrap().to_string(),
        ];
        let git = vec![cwd.join("메모/새 파일.txt"), cwd.join("git만 본 파일.txt")];
        let files = merge(&cwd, &tool, &git);
        let got: Vec<(&str, bool, bool)> = files
            .iter()
            .map(|f| (f.path.as_str(), f.tool, f.git))
            .collect();
        let outside = normalize(&outside);
        let mut want = vec![
            ("git만 본 파일.txt", false, true),
            ("가.txt", true, false),
            ("메모/새 파일.txt", true, true),
            ("메모/새 파일.TXT", true, false),
            ("없는 폴더/지운 파일.txt", true, false),
            (outside.to_str().unwrap(), true, false),
        ];
        want.sort();
        assert_eq!(got, want);
    }
}
