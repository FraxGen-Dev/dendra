use std::path::Path;

use super::*;
use crate::git::{STARTED, TIMEOUT};
use crate::scratch::Scratch;

fn git(dir: &Path, args: &[&str]) -> String {
    let who = [
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@example.invalid",
        "-c",
        "commit.gpgsign=false",
    ];
    crate::git::text_in(dir, &[&who, args].concat())
        .unwrap()
        .trim()
        .to_string()
}

fn repo(dir: &Path, file: &str) -> String {
    std::fs::create_dir_all(dir.join("services").join(file)).unwrap();
    git(dir, &["init", "-q", "-b", "main"]);
    commit(dir, file)
}

fn commit(dir: &Path, file: &str) -> String {
    let d = dir.join("services").join(file);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("글.txt"), file).unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", file]);
    git(dir, &["rev-parse", "HEAD"])
}

fn ask_with(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> (bool, String, usize) {
    let env = env.iter().map(|(k, v)| (k.to_string(), v.into())).collect();
    let before = STARTED.get();
    let o = run_kept(dir, args, &Opts::new(TIMEOUT).read_only().env(env)).unwrap();
    (
        o.success,
        o.stdout_text().trim_matches(['\n', '\0']).to_string(),
        STARTED.get() - before,
    )
}

fn ask(dir: &Path, args: &[&str]) -> (bool, String, usize) {
    ask_with(dir, args, &[])
}

fn commit_of(dir: &Path, name: &str) -> (bool, String, usize) {
    let spec = format!("{name}^{{commit}}");
    ask(dir, &["rev-parse", "--verify", "--quiet", &spec])
}

fn list(dir: &Path, rev: &str) -> (bool, String, usize) {
    ask(
        dir,
        &["ls-tree", "-d", "-z", "--name-only", rev, "--", "services/"],
    )
}

#[test]
fn 성공한_답만_기억하고_head가_옮으면_새_답이다() {
    let top = Scratch::new("답 기억");
    let dir = top.join("회사 지식");
    let one = repo(&dir, "가");
    assert_eq!(commit_of(&dir, "HEAD"), (true, one.clone(), 1));
    assert_eq!(commit_of(&dir, "HEAD"), (true, one.clone(), 0));
    assert_eq!(commit_of(&dir, &one), (true, one.clone(), 0));
    assert_eq!(list(&dir, "HEAD"), (true, "services/가".into(), 1));
    assert_eq!(list(&dir, &one), (true, "services/가".into(), 0));
    assert_eq!(
        list(&dir, "refs/heads/main"),
        (true, "services/가".into(), 0)
    );
    let two = commit(&dir, "나");
    assert_eq!(commit_of(&dir, "HEAD"), (true, two.clone(), 1));
    assert_eq!(
        list(&dir, "HEAD"),
        (true, "services/가\0services/나".into(), 1)
    );
    assert_eq!(list(&dir, &one), (true, "services/가".into(), 0));
    let gone = "0123456789012345678901234567890123456789";
    for _ in 0..2 {
        let (ok, _, started) = commit_of(&dir, gone);
        assert_eq!((ok, started), (false, 1));
    }
    let git_dir = dir.join(".git");
    let spec = format!("{one}^{{commit}}");
    let args = ["rev-parse", "--verify", "--quiet", spec.as_str()];
    let env = [("GIT_DIR", git_dir.to_str().unwrap())];
    assert_eq!(ask_with(&dir, &args, &env).2, 1);
    assert_eq!(ask_with(&dir, &args, &env).2, 1);
}

#[test]
fn 가지의_커밋과_두_커밋의_사이도_기억한다() {
    let top = Scratch::new("답 사이");
    let dir = top.join("회사 지식");
    let one = repo(&dir, "가");
    git(&dir, &["branch", "dendra/001"]);
    let two = commit(&dir, "나");
    let (main, card) = ("refs/heads/main", "refs/heads/dendra/001");
    let before = |a: &str, b: &str| {
        let (ok, _, n) = ask(&dir, &["merge-base", "--is-ancestor", a, b]);
        (ok, n)
    };
    let count = |a: &str, b: &str| {
        let (_, text, n) = ask(&dir, &["rev-list", "--count", a, "--not", b, "--"]);
        (text, n)
    };
    assert_eq!(commit_of(&dir, card), (true, one.clone(), 1));
    assert_eq!(commit_of(&dir, card), (true, one.clone(), 0));
    assert_eq!(before(card, main), (true, 1));
    assert_eq!(before(&one, &two), (true, 0));
    assert_eq!(before(main, card), (false, 1));
    assert_eq!(before(main, card), (false, 0));
    assert_eq!(count(main, card), ("1".into(), 1));
    assert_eq!(count(main, card), ("1".into(), 0));
    let three = commit(&dir, "다");
    assert_eq!(commit_of(&dir, main), (true, three, 1));
    assert_eq!(count(main, card), ("2".into(), 1));
    let gone = "0123456789012345678901234567890123456789";
    for _ in 0..2 {
        assert!(matches!(commit_of(&dir, "refs/heads/없음"), (false, _, 1)));
        assert_eq!(before(gone, main), (false, 1));
    }
    git(&dir, &["symbolic-ref", "refs/heads/dendra/002", main]);
    for _ in 0..2 {
        assert_eq!(commit_of(&dir, "refs/heads/dendra/002").2, 1);
    }
}

#[test]
fn 다른_저장소와_다시_만든_저장소의_답은_섞이지_않는다() {
    let top = Scratch::new("답 섞임");
    let (a, b) = (top.join("가 저장소"), top.join("나 저장소"));
    let one = repo(&a, "가");
    repo(&b, "나");
    assert_eq!(commit_of(&a, &one), (true, one.clone(), 1));
    let (ok, _, started) = commit_of(&b, &one);
    assert_eq!((ok, started), (false, 1));
    assert_eq!(list(&a, "HEAD").1, "services/가");
    assert_eq!(list(&b, "HEAD").1, "services/나");
    crate::scratch::remove(&a).unwrap();
    repo(&a, "다");
    let (ok, _, started) = commit_of(&a, &one);
    assert_eq!((ok, started), (false, 1));
    assert_eq!(list(&a, "HEAD"), (true, "services/다".into(), 1));
}

#[test]
fn 답을_바꿀_수_있는_것이_있으면_기억하지_않는다() {
    let top = Scratch::new("답 바뀜");
    let dir = top.join("회사 지식");
    let one = repo(&dir, "가");
    let two = commit(&dir, "나");
    assert_eq!(list(&dir, &one).1, "services/가");
    assert_eq!(list(&dir, &one).2, 0);
    let off = [("GIT_NO_REPLACE_OBJECTS", "1")];
    let args = [
        "ls-tree",
        "-d",
        "-z",
        "--name-only",
        &one,
        "--",
        "services/",
    ];
    git(&dir, &["replace", &one, &two]);
    for _ in 0..2 {
        assert_eq!(
            list(&dir, &one),
            (true, "services/가\0services/나".into(), 1)
        );
    }
    assert_eq!(ask_with(&dir, &args, &off), (true, "services/가".into(), 1));
    assert_eq!(ask_with(&dir, &args, &off), (true, "services/가".into(), 0));
    git(&dir, &["pack-refs", "--all"]);
    assert_eq!(list(&dir, &one).2, 1);
    git(&dir, &["replace", "-d", &one]);
    for mark in ["shallow", "info/grafts"] {
        let file = dir.join(".git").join(mark);
        std::fs::write(&file, "").unwrap();
        assert_eq!(list(&dir, &two).2, 1, "{mark}");
        assert_eq!(list(&dir, &two).2, 1, "{mark}");
        std::fs::remove_file(&file).unwrap();
    }
}

#[test]
fn 큰_답은_두지_않고_넘치면_오래된_것부터_버린다() {
    let key = |n: usize| Key {
        common: "c".into(),
        objects: (0, 0, SystemTime::UNIX_EPOCH),
        plain: false,
        args: vec![n.to_string()],
    };
    let mut k = Kept::default();
    k.put(key(0), 0, vec![0; ONE + 1]);
    assert!(k.answers.is_empty());
    let n = ALL / ONE + 2;
    for i in 1..=n {
        k.put(key(i), 0, vec![0; ONE]);
    }
    assert!(k.bytes <= ALL);
    assert!(!k.answers.contains_key(&key(1)));
    assert!(k.answers.contains_key(&key(n)));
    assert_eq!(k.answers.len(), k.order.len());
}
