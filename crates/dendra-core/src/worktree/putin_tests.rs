use std::path::{Path, PathBuf};
use std::process::Command;

use super::*;
use crate::scratch::Scratch;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

fn write(dir: &Path, path: &str, text: &str) {
    let p = dir.join(path);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn read(dir: &Path, path: &str) -> String {
    std::fs::read_to_string(dir.join(path)).unwrap()
}

struct T {
    _tmp: Scratch,
    root: PathBuf,
    repo: PathBuf,
}

const BASE: &str = "refs/heads/main";

fn repo_with(name: &str, autocrlf: bool) -> T {
    let tmp = Scratch::new(&format!("넣기 {name}"));
    let root = crate::paths::final_path(&tmp).unwrap();
    let repo = root.join("회사 자료");
    std::fs::create_dir_all(&repo).unwrap();
    write(&repo, "안내.txt", "하나\n둘\n셋\n넷\n다섯\n");
    write(&repo, "지울 것.txt", "지움\n");
    write(&repo, "옛 이름.txt", "이름을 바꿀 글\n그대로\n");
    write(&repo, ".gitignore", "*.log\n");
    crate::scratch::git_repo(
        &repo,
        Some("main"),
        &[
            ("user.name", "김 대표"),
            ("user.email", "test@example.invalid"),
            ("core.autocrlf", if autocrlf { "true" } else { "false" }),
        ],
        &[],
        "처음",
    );
    T {
        _tmp: tmp,
        root,
        repo,
    }
}

fn repo(name: &str) -> T {
    repo_with(name, false)
}

impl T {
    fn card(&self, n: &str, work: impl FnOnce(&Path)) -> String {
        let branch = format!("dendra/{n}");
        let wt = self.root.join(format!("작업 {n}"));
        git(
            &self.repo,
            &["worktree", "add", "-q", "-b", &branch, wt.to_str().unwrap()],
        );
        work(&wt);
        git(&wt, &["add", "-A"]);
        git(&wt, &["commit", "-q", "-m", "일"]);
        git(
            &self.repo,
            &["worktree", "remove", "--force", wt.to_str().unwrap()],
        );
        branch
    }

    fn id(&self, name: &str) -> String {
        git(&self.repo, &["rev-parse", name])
    }

    fn plan(&self, branch: &str) -> Plan {
        match look(&self.repo, BASE, branch).unwrap() {
            Look::Ready(p) => p,
            other => panic!("{other:?}"),
        }
    }

    fn put_with(&self, branch: &str, inject: Inject) -> Result<Done, String> {
        let p = self.plan(branch);
        put_in(
            &self.repo,
            BASE,
            branch,
            &p.base_id,
            &p.tip,
            "김 대표",
            "카드 001 넣음: 시험",
            inject,
        )
    }

    fn put(&self, branch: &str) -> Result<Done, String> {
        self.put_with(branch, Inject::None)
    }

    fn undo(&self, branch: &str, d: &Done, inject: Inject) -> Result<(), String> {
        undo(
            &self.repo, BASE, branch, &d.tip, &d.merge, &d.before, inject,
        )
    }

    fn state(&self) -> (String, String, Vec<(String, Vec<u8>)>) {
        fn walk(top: &Path, d: &Path, out: &mut Vec<(String, Vec<u8>)>) {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                if e.file_name() == ".git" {
                    continue;
                }
                let p = e.path();
                if p.is_dir() {
                    walk(top, &p, out);
                } else {
                    let rel = p.strip_prefix(top).unwrap().display().to_string();
                    out.push((rel, std::fs::read(&p).unwrap()));
                }
            }
        }
        let mut files = Vec::new();
        walk(&self.repo, &self.repo, &mut files);
        files.sort();
        (
            self.id("main"),
            git(&self.repo, &["diff", "--cached", "--name-status"]),
            files,
        )
    }

    fn refused(&self, branch: &str, why: &str) {
        let before = self.state();
        let p = self.plan(branch);
        let shown = preview(&self.repo, BASE, branch).unwrap().blocked.unwrap();
        assert_eq!(p.changes, self.plan(branch).changes);
        assert!(shown.contains(why), "{shown}");
        let e = self.put(branch).unwrap_err();
        assert!(e.contains(why), "{e}");
        assert_eq!(self.state(), before);
    }
}

fn usual(w: &Path) {
    write(w, "안내.txt", "하나\n둘\n셋\n넷\n다섯 고침\n");
    write(w, "새 폴더/새 글.txt", "새로\n");
    std::fs::remove_file(w.join("지울 것.txt")).unwrap();
    std::fs::rename(w.join("옛 이름.txt"), w.join("새 이름.txt")).unwrap();
}

#[test]
fn 더하고_바꾸고_지우고_이름_바꾼_것을_넣고_되돌리고_다시_넣는다() {
    let t = repo("보통");
    let b = t.card("001", usual);
    let p = t.plan(&b);
    assert_eq!(p.commits, 1);
    let listed: Vec<(Kind, &str)> = p
        .changes
        .iter()
        .map(|c| (c.kind, c.path.as_str()))
        .collect();
    assert_eq!(
        listed,
        [
            (Kind::Remove, "옛 이름.txt"),
            (Kind::Remove, "지울 것.txt"),
            (Kind::Change, "안내.txt"),
            (Kind::Add, "새 이름.txt"),
            (Kind::Add, "새 폴더/새 글.txt"),
        ]
    );
    let before = t.state();
    write(&t.repo, "내 메모.txt", "메모\n");
    write(&t.repo, "기록.log", "log\n");
    let d = t.put(&b).unwrap();
    assert_eq!(t.id("main"), d.merge);
    assert_eq!(t.id("main^1"), before.0);
    assert_eq!(t.id("main^2"), t.id(&b));
    assert_eq!(read(&t.repo, "새 폴더/새 글.txt"), "새로\n");
    assert!(read(&t.repo, "안내.txt").contains("다섯 고침"));
    assert!(!t.repo.join("지울 것.txt").exists() && !t.repo.join("옛 이름.txt").exists());
    assert_eq!(read(&t.repo, "내 메모.txt"), "메모\n");
    assert_eq!(
        git(&t.repo, &["status", "--porcelain", "--untracked-files=no"]),
        ""
    );
    assert_eq!(
        git(&t.repo, &["log", "-1", "--format=%an|%s"]),
        "김 대표|카드 001 넣음: 시험"
    );
    assert_eq!(look(&t.repo, BASE, &b).unwrap(), Look::Nothing);

    assert_eq!(
        can_undo(&t.repo, BASE, &d.merge, &d.before).unwrap().len(),
        5
    );
    git(&t.repo, &["branch", "-q", "-D", &b]);
    t.undo(&b, &d, Inject::None).unwrap();
    assert_eq!(t.id("main"), before.0);
    assert_eq!(t.id(&b), d.tip);
    assert_eq!(read(&t.repo, "지울 것.txt"), "지움\n");
    assert!(!t.repo.join("새 폴더").exists());
    assert_eq!(
        git(&t.repo, &["status", "--porcelain", "--untracked-files=no"]),
        ""
    );
    let again = t.put(&b).unwrap();
    assert_eq!(t.id("main"), again.merge);
}

#[test]
fn 줄_끝_바꾸기를_켠_저장소에도_넣는다() {
    let t = repo_with("줄 끝", true);
    std::fs::remove_file(t.repo.join("안내.txt")).unwrap();
    git(&t.repo, &["checkout", "--", "안내.txt"]);
    assert!(read(&t.repo, "안내.txt").contains("\r\n"));
    let b = t.card("001", |w| {
        write(w, "안내.txt", "하나\r\n둘\r\n셋\r\n넷\r\n다섯 고침\r\n");
        write(w, "새 글.txt", "a\r\nb\r\n");
    });
    let before = t.state();
    let d = t.put(&b).unwrap();
    assert_eq!(
        read(&t.repo, "안내.txt"),
        "하나\r\n둘\r\n셋\r\n넷\r\n다섯 고침\r\n"
    );
    assert_eq!(read(&t.repo, "새 글.txt"), "a\r\nb\r\n");
    t.undo(&b, &d, Inject::None).unwrap();
    assert_eq!(t.state(), before);
}

#[test]
fn 사람의_원본이_준비되지_않았으면_아무것도_바꾸지_않는다() {
    let t = repo("준비");
    let b = t.card("001", usual);

    write(&t.repo, "안내.txt", "내가 고치는 중\n");
    t.refused(&b, "아직 남기지 않은 바뀜이 1개");
    git(&t.repo, &["add", "안내.txt"]);
    t.refused(&b, "아직 남기지 않은 바뀜이 1개");
    git(&t.repo, &["reset", "-q", "--hard"]);

    write(&t.repo, "새 이름.txt", "내 것\n");
    t.refused(&b, "덮어쓰게");
    std::fs::remove_file(t.repo.join("새 이름.txt")).unwrap();
    write(&t.repo, "새 폴더", "내 것\n");
    t.refused(&b, "덮어쓰게");
    std::fs::remove_file(t.repo.join("새 폴더")).unwrap();

    let ignored = t.card("002", |w| {
        write(w, "a.log", "가지\n");
        git(w, &["add", "-f", "a.log"]);
    });
    write(&t.repo, "a.log", "내 기록\n");
    t.refused(&ignored, "덮어쓰게");
    std::fs::remove_file(t.repo.join("a.log")).unwrap();

    git(&t.repo, &["switch", "-q", "-c", "내가지"]);
    t.refused(&b, "내가지에 있습니다");
    git(&t.repo, &["switch", "-q", "main"]);
    git(&t.repo, &["switch", "-q", "--detach"]);
    t.refused(&b, "가지 밖의 옛 상태");
    git(&t.repo, &["switch", "-q", "main"]);

    for marker in ["MERGE_HEAD", "CHERRY_PICK_HEAD", "BISECT_LOG"] {
        let f = t.repo.join(".git").join(marker);
        std::fs::write(&f, format!("{}\n", t.id("main"))).unwrap();
        t.refused(&b, "끝나지 않았습니다");
        std::fs::remove_file(f).unwrap();
    }
    std::fs::create_dir(t.repo.join(".git/rebase-merge")).unwrap();
    t.refused(&b, "끝나지 않았습니다");
    std::fs::remove_dir(t.repo.join(".git/rebase-merge")).unwrap();

    std::fs::write(t.repo.join(".git/index.lock"), "").unwrap();
    t.refused(&b, "index.lock");
    std::fs::remove_file(t.repo.join(".git/index.lock")).unwrap();

    git(&t.repo, &["update-index", "--assume-unchanged", "안내.txt"]);
    write(&t.repo, "안내.txt", "숨긴 고침\n");
    t.refused(&b, "표시해 둔 파일");
    git(
        &t.repo,
        &["update-index", "--no-assume-unchanged", "안내.txt"],
    );
    git(&t.repo, &["checkout", "-q", "--", "안내.txt"]);

    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(t.repo.join("안내.txt"))
            .unwrap();
        t.refused(&b, "열려 있는 파일");
        drop(held);
    }
    t.put(&b).unwrap();
}

#[cfg(windows)]
#[test]
fn 다른_곳으로_이어지는_폴더_너머로는_쓰지_않는다() {
    let t = repo("정션");
    let b = t.card("001", |w| write(w, "이음/글.txt", "가지\n"));
    let other = t.root.join("남의 폴더");
    std::fs::create_dir_all(&other).unwrap();
    let out = Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(t.repo.join("이음"))
        .arg(&other)
        .output()
        .unwrap();
    assert!(out.status.success());
    let p = t.plan(&b);
    let e = t.put(&b).unwrap_err();
    assert!(e.contains("다른 곳으로 이어지는"), "{e}");
    assert_eq!(t.id("main"), p.base_id);
    assert!(!other.join("글.txt").exists());
    std::fs::remove_dir(t.repo.join("이음")).unwrap();
}

#[test]
fn 미리_본_뒤에_원본이나_가지가_움직이면_넣지_않는다() {
    let t = repo("움직임");
    let b = t.card("001", usual);
    let p = t.plan(&b);
    let go = |base: &str, tip: &str| {
        put_in(&t.repo, BASE, &b, base, tip, "김 대표", "m", Inject::None).unwrap_err()
    };
    write(&t.repo, "다른 글.txt", "사람이\n");
    git(&t.repo, &["add", "-A"]);
    git(&t.repo, &["commit", "-q", "-m", "사람의 저장"]);
    let before = t.state();
    assert!(go(&p.base_id, &p.tip).contains("바뀌었습니다"));
    let now = t.plan(&b);
    let tree = git(&t.repo, &["rev-parse", &format!("{b}^{{tree}}")]);
    let next = git(&t.repo, &["commit-tree", &tree, "-p", &p.tip, "-m", "뒤"]);
    git(&t.repo, &["update-ref", &format!("refs/heads/{b}"), &next]);
    assert!(go(&now.base_id, &now.tip).contains("바뀌었습니다"));
    assert_eq!(t.state(), before);
}

#[test]
fn 겹치면_파일을_알리고_아무것도_쓰지_않는다() {
    let t = repo("겹침");
    let b = t.card("001", |w| write(w, "안내.txt", "가지의 글\n"));
    write(&t.repo, "안내.txt", "원본의 글\n");
    git(&t.repo, &["commit", "-q", "-am", "원본 고침"]);
    let before = t.state();
    assert_eq!(
        look(&t.repo, BASE, &b).unwrap(),
        Look::Conflict(vec!["안내.txt".into()])
    );
    assert_eq!(t.state(), before);
    assert!(!read(&t.repo, "안내.txt").contains("<<<<"));
}

#[test]
fn 넣을_것이_없으면_없다고_한다() {
    let t = repo("없음");
    assert_eq!(look(&t.repo, BASE, "dendra/009").unwrap(), Look::Nothing);
    git(&t.repo, &["branch", "dendra/001"]);
    assert_eq!(look(&t.repo, BASE, "dendra/001").unwrap(), Look::Nothing);
    let b = t.card("002", |w| write(w, "안내.txt", "같은 글\n"));
    write(&t.repo, "안내.txt", "같은 글\n");
    git(&t.repo, &["commit", "-q", "-am", "사람도 같게"]);
    assert_eq!(look(&t.repo, BASE, &b).unwrap(), Look::Nothing);
    let e = look(&t.repo, "refs/heads/dendra/001", &b).unwrap_err();
    assert!(e.contains("이어 만든"), "{e}");
}

#[test]
fn 두_카드를_차례로_넣는다() {
    let t = repo("둘");
    let a = t.card("001", |w| write(w, "하나.txt", "1\n"));
    let b = t.card("002", |w| write(w, "둘.txt", "2\n"));
    let first = t.put(&a).unwrap();
    t.put(&b).unwrap();
    assert_eq!(read(&t.repo, "하나.txt"), "1\n");
    assert_eq!(read(&t.repo, "둘.txt"), "2\n");
    let before = t.state();
    let e = t.undo(&a, &first, Inject::None).unwrap_err();
    assert!(e.contains("다른 저장"), "{e}");
    assert_eq!(t.state(), before);
}

#[test]
fn 원격에_올라간_것은_되돌리지_않는다() {
    let t = repo("올림");
    let b = t.card("001", usual);
    let d = t.put(&b).unwrap();
    let far = t.root.join("원격.git");
    git(&t.root, &["init", "-q", "--bare", far.to_str().unwrap()]);
    git(&t.repo, &["remote", "add", "origin", far.to_str().unwrap()]);

    git(&t.repo, &["push", "-q", "origin", "main"]);
    let next = t.card("002", |w| write(w, "다음.txt", "다음\n"));
    assert!(preview(&t.repo, BASE, &next).unwrap().remote);
    let before = t.state();
    let e = t.undo(&b, &d, Inject::None).unwrap_err();
    assert!(e.contains("원격"), "{e}");
    assert_eq!(t.state(), before);
}

#[test]
fn 되돌리기도_준비되지_않았으면_하지_않는다() {
    let t = repo("되돌림");
    let b = t.card("001", usual);
    let d = t.put(&b).unwrap();
    write(&t.repo, "안내.txt", "내가 고치는 중\n");
    let before = t.state();
    let e = t.undo(&b, &d, Inject::None).unwrap_err();
    assert!(e.contains("아직 남기지 않은"), "{e}");
    assert_eq!(t.state(), before);
    git(&t.repo, &["checkout", "-q", "--", "안내.txt"]);
    write(&t.repo, "지울 것.txt", "새로 만든 내 것\n");
    let before = t.state();
    let e = t.undo(&b, &d, Inject::None).unwrap_err();
    assert!(e.contains("덮어쓰게"), "{e}");
    assert_eq!(t.state(), before);
}

#[test]
fn 중간에_실패하면_처음대로다() {
    for (autocrlf, inject) in [
        (false, Inject::AfterCommit),
        (false, Inject::AfterCheckout),
        (true, Inject::AfterCheckout),
    ] {
        let t = repo_with("실패", autocrlf);
        let b = t.card("001", usual);
        write(&t.repo, "내 메모.txt", "메모\n");
        let before = t.state();
        let e = t.put_with(&b, inject).unwrap_err();
        assert!(e.contains("처음대로"), "{e}");
        assert_eq!(t.state(), before);
        assert!(!t.repo.join("새 폴더").exists());
        assert_eq!(
            git(&t.repo, &["status", "--porcelain", "--untracked-files=no"]),
            ""
        );
        let d = t.put(&b).unwrap();
        let after = t.state();
        assert!(t.undo(&b, &d, inject).is_err());
        assert_eq!(t.state(), after);
    }
}

#[test]
fn 되쓸_때_그사이_사람이_저장한_것은_건드리지_않는다() {
    let t = repo("그사이");
    let b = t.card("001", |w| {
        usual(w);
        write(w, "표.txt", "새 표\n");
    });
    let p = t.plan(&b);
    let r = Repo::open(&t.repo).unwrap();
    let shot = Snapshot::take(&r, &p.changes).unwrap();
    write(&t.repo, "안내.txt", "방금 고침\n");
    write(&t.repo, "표.txt", "내가 만든 표\n");
    let left = shot.restore(&r, &p.tree, &p.changes, false);
    assert_eq!(left.len(), 2, "{left:?}");
    assert_eq!(read(&t.repo, "안내.txt"), "방금 고침\n");
    assert_eq!(read(&t.repo, "표.txt"), "내가 만든 표\n");
    git(&t.repo, &["checkout", "-q", "--", "안내.txt"]);
    std::fs::remove_file(t.repo.join("표.txt")).unwrap();
    let before = t.state();
    r.write(&["read-tree", "-m", "-u", &p.base_id, &p.tree])
        .unwrap();
    assert_ne!(t.state(), before);
    assert!(
        shot.restore(&r, &p.tree, &p.changes, true).is_empty(),
        "되쓰지 못함"
    );
    assert_eq!(t.state(), before);
}

#[test]
fn 원본의_훅과_설정_훅은_돌지_않는다() {
    let t = repo("훅");
    let b = t.card("001", usual);
    let mark = t.root.join("훅이 돌았다");
    let script =
        format!("#!/bin/sh\necho x >> \"{}\"\nexit 1\n", mark.display()).replace('\\', "/");
    for h in [
        "post-merge",
        "post-checkout",
        "reference-transaction",
        "pre-commit",
        "pre-merge-commit",
        "commit-msg",
        "post-commit",
        "post-index-change",
        "post-rewrite",
    ] {
        let p = t.repo.join(".git/hooks").join(h);
        std::fs::write(&p, &script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    let said = format!("echo x >> \"{}\"", mark.display()).replace('\\', "/");
    git(&t.repo, &["config", "hook.엿보기.command", &said]);
    for e in [
        "reference-transaction",
        "post-index-change",
        "post-checkout",
    ] {
        git(&t.repo, &["config", "--add", "hook.엿보기.event", e]);
    }
    git(&t.repo, &["config", "core.fsmonitor", &said]);
    let d = t.put(&b).unwrap();
    t.undo(&b, &d, Inject::None).unwrap();
    assert!(!mark.exists(), "{}", read(&t.root, "훅이 돌았다"));
}

#[test]
fn filter_속성이_걸린_저장소는_넣지_않고_설정의_명령도_돌지_않는다() {
    for configured in [true, false] {
        let t = repo("필터");
        let mark = t.root.join("필터가 돌았다");
        if configured {
            let said = format!("sh -c 'echo x >> \"{}\"; cat'", mark.display()).replace('\\', "/");
            for k in ["clean", "smudge"] {
                git(&t.repo, &["config", &format!("filter.엿보기.{k}"), &said]);
            }
            git(&t.repo, &["config", "filter.엿보기.required", "true"]);
        }
        let b = t.card("001", |w| {
            write(w, "자료.bin", "x\n");
            git(w, &["add", "자료.bin"]);
            write(w, ".gitattributes", "* filter=엿보기\n");
            git(
                w,
                &[
                    "-c",
                    "filter.엿보기.clean=cat",
                    "-c",
                    "filter.엿보기.smudge=cat",
                    "add",
                    ".gitattributes",
                ],
            );
            git(
                w,
                &[
                    "-c",
                    "filter.엿보기.clean=cat",
                    "commit",
                    "-q",
                    "-m",
                    "속성",
                ],
            );
            write(w, "끝.txt", "끝\n");
        });
        let _ = std::fs::remove_file(&mark);
        let before = t.state();
        let e = look(&t.repo, BASE, &b).unwrap_err();
        assert!(e.contains("filter"), "{e}");
        assert_eq!(t.state().0, before.0);
        assert!(!mark.exists());
    }
}

#[test]
fn 합치기_드라이버는_돌지_않고_겹침이_된다() {
    let t = repo("드라이버");
    let mark = t.root.join("드라이버가 돌았다");
    let said = format!("sh -c 'echo x >> \"{}\"'", mark.display()).replace('\\', "/");
    git(&t.repo, &["config", "merge.엿보기.driver", &said]);
    std::fs::write(
        t.repo.join(".git/info/attributes"),
        "안내.txt merge=엿보기\n",
    )
    .unwrap();
    let b = t.card("001", |w| {
        write(w, "안내.txt", "하나 가지\n둘\n셋\n넷\n다섯\n")
    });
    write(&t.repo, "안내.txt", "하나\n둘\n셋\n넷\n다섯 원본\n");
    git(&t.repo, &["commit", "-q", "-am", "원본"]);
    assert!(matches!(
        look(&t.repo, BASE, &b).unwrap(),
        Look::Conflict(_)
    ));
    assert!(!mark.exists());
}

fn with_entry(t: &T, n: &str, mode: &str, path: &str) -> String {
    let id = if mode == "160000" {
        t.id("main")
    } else {
        git(&t.repo, &["hash-object", "-w", "안내.txt"])
    };
    let index = t.root.join(format!("색인 {n}"));
    let run = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(&t.repo)
            .env("GIT_INDEX_FILE", &index)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    run(&["read-tree", "main"]);
    run(&[
        "update-index",
        "--add",
        "--cacheinfo",
        &format!("{mode},{id},{path}"),
    ]);
    let tree = run(&["write-tree"]);
    let commit = run(&["commit-tree", &tree, "-p", "main", "-m", "일"]);
    let branch = format!("dendra/{n}");
    git(
        &t.repo,
        &["update-ref", &format!("refs/heads/{branch}"), &commit],
    );
    branch
}

#[test]
fn 링크와_하위_모듈과_비밀_이름은_거절한다() {
    let t = repo("거절");
    for (n, mode, path, why) in [
        ("001", "120000", "바로 가기", "링크"),
        ("002", "160000", "부품", "하위 모듈"),
        ("003", "100644", "설정/.env", "비밀"),
        ("004", "100644", "server.key", "비밀"),
    ] {
        let b = with_entry(&t, n, mode, path);
        let before = t.state();
        let e = look(&t.repo, BASE, &b).unwrap_err();
        assert!(e.contains(why) && e.contains(path), "{e}");
        assert_eq!(t.state(), before);
    }
    let b = t.card("005", |w| {
        write(w, ".env.local", "X=1\n");
        git(w, &["add", "-f", ".env.local"]);
        git(w, &["commit", "-q", "-m", "잠깐"]);
        git(w, &["rm", "-q", ".env.local"]);
        write(w, "글.txt", "글\n");
    });
    assert!(look(&t.repo, BASE, &b).unwrap_err().contains("비밀"));
}

#[test]
fn 실행되는_파일은_알린다() {
    let t = repo("실행");
    let b = t.card("001", |w| {
        write(w, ".github/workflows/ci.yml", "x\n");
        write(w, "tools/Build.CMD", "x\n");
        write(w, "글.txt", "x\n");
    });
    assert_eq!(
        t.plan(&b).runs,
        [".github/workflows/ci.yml", "tools/Build.CMD"]
    );
    for p in [
        ".gitlab-ci.yml",
        "a/package.json",
        "Makefile",
        "a/.vscode/tasks.json",
        ".husky/pre-commit",
        ".gitattributes",
        ".gitmodules",
        ".claude/settings.json",
        ".mcp.json",
        "CLAUDE.md",
        "x/AGENTS.md",
        ".codex/config.toml",
        "run.ps1",
        "run.sh",
        "run.bat",
        "도구/설치.EXE",
        "a/바로 가기.lnk",
        "표/매출.xlsm",
        "Dockerfile.dev",
        ".pre-commit-config.yaml",
    ] {
        assert!(runs_something(p), "{p}");
    }
    for p in ["docs/package.json.md", "표/매출.xlsx", "글.md"] {
        assert!(!runs_something(p), "{p}");
    }
}
