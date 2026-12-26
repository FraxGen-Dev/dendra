use std::path::Path;
use std::process::Command;

use super::*;
use crate::scratch::Scratch;

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    out.status
        .success()
        .then(|| String::from_utf8(out.stdout).unwrap().trim().to_string())
}

fn run(dir: &Path, args: &[&str]) {
    assert!(git(dir, args).is_some(), "git {args:?}");
}

fn commit(dir: &Path) {
    run(dir, &["commit", "-q", "--allow-empty", "-m", "한 일"]);
}

fn answer(got: Peek<String>, git: Option<String>, what: &str) {
    match git {
        Some(v) => assert_eq!(got, Peek::Found(v), "{what}"),
        None => assert_eq!(got, Peek::Missing, "{what}"),
    }
}

fn same(dir: &Path, refs: &[&str], what: &str) {
    let r = Repo::open(dir).unwrap_or_else(|| panic!("{what}"));
    answer(
        r.head(),
        git(dir, &["rev-parse", "--verify", "-q", "HEAD"]),
        what,
    );
    answer(
        r.head_ref(),
        git(dir, &["symbolic-ref", "-q", "HEAD"]),
        what,
    );
    for n in refs {
        answer(
            r.ref_id(n),
            git(dir, &["show-ref", "--verify", "--hash", n]),
            what,
        );
    }
}

#[test]
fn 파일에서_읽은_답은_git의_답과_같다() {
    let top = Scratch::new("파일로 읽기");
    let dir = top.join("회사 지식");
    std::fs::create_dir_all(dir.join("안 폴더")).unwrap();
    run(&dir, &["init", "-q", "-b", "main"]);
    let korean = "refs/heads/기능/결제-고침";
    let all = [
        "refs/heads/main",
        korean,
        "refs/heads/곁",
        "refs/heads/없음",
        "refs/heads/기능",
        "refs/remotes/origin/main",
    ];
    same(&dir, &all, "첫 커밋 전");
    commit(&dir);
    same(&dir, &all, "보통");
    run(&dir, &["checkout", "-q", "-b", "기능/결제-고침"]);
    commit(&dir);
    run(&dir, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    same(&dir, &all, "한글과 /가 든 가지");
    run(&dir, &["pack-refs", "--all"]);
    assert!(!dir.join(".git/refs/heads/main").exists());
    same(&dir, &all, "packed-refs만");
    commit(&dir);
    same(&dir, &all, "낱개 파일과 packed-refs가 함께");
    run(&dir, &["checkout", "-q", "--detach"]);
    commit(&dir);
    same(&dir, &all, "detached");

    let side = top.join("곁 작업");
    run(
        &dir,
        &["worktree", "add", "-q", "-b", "곁", side.to_str().unwrap()],
    );
    commit(&side);
    same(&side, &all, "연결된 worktree");
    same(&dir, &all, "worktree를 둔 원래 저장소");

    run(&dir, &["checkout", "-q", "main"]);
    run(&dir, &["update-ref", "-d", "refs/heads/main"]);
    same(&dir, &all, "가지가 지워진 HEAD");

    assert!(Repo::open(&dir.join("안 폴더")).is_none());
    let r = Repo::open(&dir).unwrap();
    for n in [
        "main",
        "HEAD",
        "refs/tags/v1",
        "refs/heads/../main",
        "refs/heads/a\\b",
        "refs/heads/a:b",
        "refs/heads/빈 칸",
        "refs/heads/con",
        "refs/heads/main.",
    ] {
        assert_eq!(r.ref_id(n), Peek::Unknown, "{n}");
    }

    let head = dir.join(".git/HEAD");
    for bad in [
        "ref: refs/heads/main\r\n",
        "ref: refs/heads/main",
        "ref:  refs/heads/main\n",
        "ref: refs/heads/../x\n",
        "ABCDEF0123456789ABCDEF0123456789ABCDEF01\n",
        "0123\n",
        "",
    ] {
        std::fs::write(&head, bad).unwrap();
        let r = Repo::open(&dir).unwrap();
        assert_eq!(
            (r.head(), r.head_ref()),
            (Peek::Unknown, Peek::Unknown),
            "{bad:?}"
        );
    }
    std::fs::write(&head, "ref: refs/heads/main\n").unwrap();

    let loose = dir.join(".git/refs/heads/main");
    for bad in ["ref: refs/heads/곁\n", "깨짐\n"] {
        std::fs::write(&loose, bad).unwrap();
        let r = Repo::open(&dir).unwrap();
        assert_eq!(r.head(), Peek::Unknown, "{bad:?}");
        assert_eq!(r.head_ref(), Peek::Unknown, "{bad:?}");
        assert_eq!(r.ref_id("refs/heads/main"), Peek::Unknown, "{bad:?}");
    }
    std::fs::remove_file(&loose).unwrap();
    std::fs::write(dir.join(".git/packed-refs"), "읽을 수 없는 줄\n").unwrap();
    let r = Repo::open(&dir).unwrap();
    assert_eq!(r.head(), Peek::Unknown);
    assert_eq!(r.ref_id("refs/heads/없음"), Peek::Unknown);
}

#[test]
fn 다른_형식과_링크() {
    let top = Scratch::new("파일로 읽기 형식");

    let long = top.join("긴 이름");
    std::fs::create_dir_all(&long).unwrap();
    run(
        &long,
        &["init", "-q", "-b", "main", "--object-format=sha256"],
    );
    commit(&long);
    same(&long, &["refs/heads/main"], "SHA-256");

    let table = top.join("표");
    std::fs::create_dir_all(&table).unwrap();
    if git(&table, &["init", "-q", "--ref-format=reftable"]).is_some() {
        assert!(Repo::open(&table).is_none());
    }

    let linked = top.join("이은 것");
    std::fs::create_dir_all(&linked).unwrap();
    let (from, to) = (linked.join(".git"), long.join(".git"));
    #[cfg(windows)]
    {
        let out = Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&from)
            .arg(&to)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(&to, &from).unwrap();
    assert!(Repo::open(&linked).is_none());
    #[cfg(windows)]
    std::fs::remove_dir(&from).unwrap();
    #[cfg(unix)]
    std::fs::remove_file(&from).unwrap();
}
