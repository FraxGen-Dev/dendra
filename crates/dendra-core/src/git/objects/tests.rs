use std::path::Path;
use std::process::Command;

use super::*;
use crate::scratch::Scratch;

fn git(dir: &Path, args: &[&str]) -> Vec<u8> {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
        .args(["-c", "core.quotepath=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}");
    out.stdout
}

fn text(dir: &Path, args: &[&str]) -> String {
    String::from_utf8(git(dir, args))
        .unwrap()
        .trim()
        .to_string()
}

fn open(dir: &Path) -> Objects {
    let opts = crate::git::Opts::new(std::time::Duration::from_secs(20)).read_only();
    crate::git::objects(dir, &opts).expect("낱개 개체")
}

fn noise(n: usize) -> Vec<u8> {
    let mut x = 88172645463325252u64;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

#[test]
fn 이름을_세는_법이_정해진_답과_같다() {
    for (say, want) in [
        ("", "da39a3ee5e6b4b0d3255bfef95601890afd80709"),
        ("abc", "a9993e364706816aba3e25717850c26c9cd0d89d"),
        (
            "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1",
        ),
    ] {
        assert_eq!(hex(&sha1(&[say.as_bytes()])), want);
    }
    let all = noise(300);
    let want = sha1(&[&all]);
    for at in 0..=all.len() {
        assert_eq!(sha1(&[&all[..at], &all[at..]]), want, "{at}");
    }
}

#[test]
fn 낱개_개체를_git과_같게_읽고_깨졌으면_답하지_않는다() {
    let s = Scratch::new("낱개 개체 읽기");
    let dir = s.path().join("회사 자료");
    std::fs::create_dir_all(dir.join("규칙 모음").join("안")).unwrap();
    git(&dir, &["init", "-q"]);
    let long: String = (0..4000)
        .map(|n| format!("- 줄 {n}: 값은 {}개다\n", n * 7 % 113))
        .collect();
    for (name, body) in [
        ("빈 것.md", Vec::new()),
        ("짧은 것.md", b"a\n".to_vec()),
        ("규칙 모음/긴 것.md", long.into_bytes()),
        ("규칙 모음/안/같은 글자.md", vec![b'z'; 70_000]),
        ("눌리지 않는 것.bin", noise(90_000)),
    ] {
        std::fs::write(dir.join(name), body).unwrap();
    }
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "처음"]);
    let o = open(&dir);
    let head = text(&dir, &["rev-parse", "HEAD"]);
    let top = text(&dir, &["rev-parse", "HEAD^{tree}"]);
    assert_eq!(o.tree_of(&head).as_deref(), Some(top.as_str()));
    let list = text(&dir, &["ls-tree", "-r", "-t", "HEAD"]);
    let mut seen = 0;
    for line in list.lines() {
        let id = line.split_whitespace().nth(2).unwrap();
        let kind = line.split_whitespace().nth(1).unwrap();
        let (k, body) = o.read(id).unwrap_or_else(|| panic!("{line}"));
        assert_eq!(
            (k.as_str(), body),
            (kind, git(&dir, &["cat-file", kind, id]))
        );
        seen += 1;
    }
    assert_eq!(seen, 7);
    let names: Vec<String> = o.tree(&top).unwrap().into_iter().map(|t| t.1).collect();
    let want = text(&dir, &["ls-tree", "--name-only", "HEAD"]);
    assert_eq!(names, want.lines().collect::<Vec<_>>());

    let id = text(&dir, &["rev-parse", "HEAD:규칙 모음/긴 것.md"]);
    let at = dir.join(".git/objects").join(&id[..2]).join(&id[2..]);
    let good = std::fs::read(&at).unwrap();
    let mut open_up = std::fs::metadata(&at).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    open_up.set_readonly(false);
    std::fs::set_permissions(&at, open_up).unwrap();
    for n in [2, 40, good.len() / 2, good.len() - 6] {
        let mut bad = good.clone();
        bad[n] ^= 0x10;
        std::fs::write(&at, &bad).unwrap();
        assert!(o.read(&id).is_none(), "{n}");
        std::fs::write(&at, &good[..n]).unwrap();
        assert!(o.read(&id).is_none(), "{n}까지");
    }
    std::fs::write(&at, &good).unwrap();
    assert!(o.read(&id).is_some());
    for odd in ["", "../../config", &id[..39], &id.to_uppercase()] {
        assert!(o.read(odd).is_none(), "{odd}");
    }

    git(&dir, &["gc", "-q", "--prune=now"]);
    assert!(open(&dir).read(&id).is_none());
    git(
        &dir,
        &[
            "replace",
            &id,
            &text(&dir, &["rev-parse", "HEAD:짧은 것.md"]),
        ],
    );
    let opts = crate::git::Opts::new(std::time::Duration::from_secs(20)).read_only();
    assert!(crate::git::objects(&dir, &opts).is_none());
}

#[test]
fn 작업_폴더의_파일은_내용이_같을_때만_쓴다() {
    let s = Scratch::new("같은 파일");
    let p = s.path().join("안내.md");
    let id = hex(&sha1(&[b"blob 6\0", b"a\nb\r\nc"]));
    for same in ["a\nb\r\nc", "a\r\nb\r\r\nc"] {
        std::fs::write(&p, same).unwrap();
        assert_eq!(same_file(&p, &id).unwrap(), b"a\nb\r\nc");
    }
    let id = hex(&sha1(&[b"blob 6\0", "가\nb\n".as_bytes()]));
    std::fs::write(&p, "가\r\nb\r\n").unwrap();
    assert_eq!(same_file(&p, &id).unwrap(), "가\nb\n".as_bytes());
    std::fs::write(&p, "가\r\nc\r\n").unwrap();
    assert!(same_file(&p, &id).is_none());
    assert!(same_file(s.path(), &id).is_none() && same_file(&s.path().join("없음"), &id).is_none());
}
