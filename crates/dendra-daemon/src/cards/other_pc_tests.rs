use std::path::{Path, PathBuf};

use dendra_core::proto::{Request, Response};
use dendra_core::store::{Node, Store};

use super::*;
use crate::transcript::Backup;

fn git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to.join(e.file_name()));
        } else {
            std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
    }
}

fn identify(dir: &Path) {
    git(dir, &["config", "user.name", "시험 사용자"]);
    git(dir, &["config", "user.email", "test@example.invalid"]);
    git(dir, &["config", "core.autocrlf", "false"]);
}

fn knowledge(at: &Path) -> PathBuf {
    let template = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("template")
        .join("ko");
    copy_dir(&template, at);
    git(at, &["init", "-q", "-b", "main"]);
    identify(at);
    git(at, &["add", "-A"]);
    git(at, &["commit", "-q", "-m", "뼈대"]);
    at.to_path_buf()
}

fn pc(data: &Path) -> Sessions {
    std::fs::create_dir_all(data).unwrap();
    Sessions::new(
        Store::open(&data.join("dendra.db")).unwrap(),
        Box::new(dendra_core::adapter::claude::ClaudeAdapter),
        Backup::new(data.join("transcripts")),
    )
    .with_data(data.to_path_buf())
}

fn connect_to(s: &Sessions, repo: &Path) {
    let r = handle(
        &Request::KnowledgeConnect {
            path: repo.to_str().unwrap().into(),
            hr_plan: None,
            anyway: false,
        },
        s,
    );
    assert!(matches!(r, Response::Knowledge { .. }), "{r:?}");
}

fn new(s: &Sessions, title: &str) -> u32 {
    let r = handle(
        &Request::CardNew {
            title: title.into(),
            service: None,
            feature: None,
            role: None,
            conditions: vec!["글이 있다".into()],
            body: None,
            requester: Some("김 대표".into()),
        },
        s,
    );
    let Response::CardChange { change } = r else {
        panic!("{r:?}")
    };
    change.cards[0].number
}

fn open_card(s: &Sessions, number: u32) -> Node {
    let r = handle(&Request::CardSession { number, cwd: None }, s);
    let Response::CardSession { node, .. } = r else {
        panic!("{r:?}")
    };
    *node
}

fn read(s: &Sessions, number: u32) -> Card {
    open(s).unwrap().0.get(number).unwrap()
}

fn untag(repo: &Path, s: &Sessions) {
    let tag = crate::board_sync::this_pc(s).unwrap();
    for e in std::fs::read_dir(repo.join("board").join("cards"))
        .unwrap()
        .flatten()
    {
        let text = std::fs::read_to_string(e.path()).unwrap();
        std::fs::write(e.path(), text.replace(&format!("@{tag}"), "")).unwrap();
    }
    git(repo, &["commit", "-qam", "옛 판이 적은 꼴"]);
}

#[test]
fn 복제한_저장소의_카드는_다른_pc의_상관없는_노드에_붙지_않는다() {
    let tmp = crate::scratch::Scratch::new("다른 PC 카드");
    let repo = knowledge(&tmp.join("지식 저장소"));
    let a = pc(&tmp.join("자료 가"));
    connect_to(&a, &repo);
    assert_eq!(new(&a, "첫 카드"), 1);
    assert_eq!(new(&a, "둘째 카드"), 2);
    let first = open_card(&a, 1);
    let second = open_card(&a, 2);
    let text = std::fs::read_to_string(repo.join(&read(&a, 1).file)).unwrap();
    let tag = crate::board_sync::this_pc(&a).unwrap();
    assert!(
        text.contains(&format!("- 노드: {}@{tag}", first.id)),
        "{text}"
    );

    untag(&repo, &a);
    let r = handle(
        &Request::CardEdit {
            number: 2,
            title: Some("고친 제목".into()),
            conditions: None,
            by: Some("김 대표".into()),
            seen: None,
        },
        &a,
    );
    assert!(matches!(r, Response::CardChange { .. }), "{r:?}");
    assert_eq!(read(&a, 1).node_id, Some(first.id));
    assert_eq!(read(&a, 2).node_id, Some(second.id));
    let again = open_card(&a, 1);
    assert_eq!(
        (again.id, again.native_session_id),
        (first.id, first.native_session_id.clone())
    );

    let there = tmp.join("가져간 저장소");
    git(
        &tmp,
        &[
            "clone",
            "-q",
            repo.to_str().unwrap(),
            there.to_str().unwrap(),
        ],
    );
    identify(&there);
    let b = pc(&tmp.join("자료 나"));
    connect_to(&b, &there);
    assert_eq!(new(&b, "저쪽 카드"), 3);
    let other = open_card(&b, 3);
    assert_eq!(other.id, first.id, "번호가 겹치는 상황이어야 한다");
    let c = read(&b, 1);
    assert_eq!(c.node_id, None, "{c:?}");
    assert_eq!(c.node_label.as_deref(), Some("노드 1@?"));
    assert_eq!(c.workers, ["노드 1@?"]);
    let mine = open_card(&b, 1);
    assert_ne!(mine.id, other.id);
    assert_ne!(mine.native_session_id, first.native_session_id);
    assert_eq!(open_card(&b, 1).id, mine.id);
    assert_eq!(read(&b, 1).node_id, Some(mine.id));
    let text = std::fs::read_to_string(there.join(&c.file)).unwrap();
    assert!(text.lines().any(|l| l == "- 노드: 1"), "{text}");
    assert!(dendra_core::board::is_worker(
        &read(&b, 1).workers,
        "노드 1"
    ));
}

#[test]
fn 남의_저장소는_그래도_연결한다고_해야_연결한다() {
    let tmp = crate::scratch::Scratch::new("남의 저장소");
    let repo = tmp.join("그냥 저장소");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    identify(&repo);
    std::fs::write(repo.join("README.md"), "글\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "처음"]);
    let s = pc(&tmp.join("자료"));
    let ask = |anyway| {
        handle(
            &Request::KnowledgeConnect {
                path: repo.to_str().unwrap().into(),
                hr_plan: None,
                anyway,
            },
            &s,
        )
    };
    let r = ask(false);
    assert!(matches!(r, Response::ConnectAsk { .. }), "{r:?}");
    assert!(s.knowledge_repo().unwrap().is_none());
    let left: Vec<_> = std::fs::read_dir(&repo)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left.len(), 2, "{left:?}");
    let r = ask(true);
    assert!(matches!(r, Response::Knowledge { .. }), "{r:?}");
    let r = ask(false);
    assert!(matches!(r, Response::Knowledge { .. }), "{r:?}");
}

#[test]
fn 번호와_제목이_우연히_같아도_다른_저장소의_노드는_가져오지_않는다() {
    let tmp = crate::scratch::Scratch::new("번호 겹침");
    let repo = knowledge(&tmp.join("지식 저장소"));
    let a = pc(&tmp.join("자료 가"));
    connect_to(&a, &repo);
    new(&a, "첫 카드");
    open_card(&a, 1);
    untag(&repo, &a);

    let own = knowledge(&tmp.join("내 저장소"));
    let b = pc(&tmp.join("자료 나"));
    connect_to(&b, &own);
    new(&b, "첫 카드");
    let old = open_card(&b, 1);
    assert_eq!(old.id, 1);
    let there = tmp.join("가져간 저장소");
    git(
        &tmp,
        &[
            "clone",
            "-q",
            repo.to_str().unwrap(),
            there.to_str().unwrap(),
        ],
    );
    identify(&there);
    connect_to(&b, &there);
    assert_eq!(read(&b, 1).node_id, None);
    assert_ne!(open_card(&b, 1).id, old.id);
}
