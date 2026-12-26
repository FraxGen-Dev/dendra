use std::path::Path;

use dendra_core::board::{Card, State};
use dendra_core::paths;
use dendra_core::proto::{Request, Response};
use dendra_core::store::Store;

use super::{apply, refused_key};
use crate::session::Sessions;

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), t).unwrap();
        }
    }
}

struct Company {
    s: Sessions,
    _tmp: crate::scratch::Scratch,
}

impl Company {
    fn new(name: &str) -> Company {
        let tmp = crate::scratch::Scratch::new(name);
        let root = tmp.to_path_buf();
        let repo = root.join(paths::native(r"회사 자료\지식 저장소"));
        copy_dir(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("..")
                .join("template")
                .join("ko"),
            &repo,
        );
        crate::scratch::git_repo(
            &repo,
            None,
            &[
                ("user.name", "김 대표"),
                ("user.email", "test@example.invalid"),
                ("core.autocrlf", "false"),
            ],
            &[],
            "뼈대",
        );
        let data = root.join(paths::native(r"데이터 폴더\Dendra"));
        std::fs::create_dir_all(&data).unwrap();
        let s = Sessions::new(
            Store::open(&data.join("dendra.db")).unwrap(),
            Box::new(dendra_core::adapter::claude::ClaudeAdapter),
            crate::transcript::Backup::new(data.join("transcripts")),
        )
        .with_data(data.clone())
        .with_dndr(std::env::current_exe().unwrap());
        crate::cards::handle(
            &Request::KnowledgeConnect {
                path: repo.to_str().unwrap().into(),
                hr_plan: None,
                anyway: false,
            },
            &s,
        );
        Company { s, _tmp: tmp }
    }

    fn work(&self, conditions: &[&str]) -> (u32, i64) {
        let Response::CardChange { change } = crate::cards::handle(
            &Request::CardNew {
                title: "휴강 문자".into(),
                service: None,
                feature: None,
                role: None,
                conditions: conditions.iter().map(|c| c.to_string()).collect(),
                body: None,
                requester: None,
            },
            &self.s,
        ) else {
            panic!()
        };
        let no = change.cards[0].number;
        let Response::CardSession { node, .. } = crate::cards::handle(
            &Request::CardSession {
                number: no,
                cwd: None,
            },
            &self.s,
        ) else {
            panic!()
        };
        if !conditions.is_empty() {
            let r = crate::cards::handle(
                &Request::CardMove {
                    number: no,
                    to: "진행".into(),
                    by: Some("김 대표".into()),
                    reason: None,
                    waiting: None,
                },
                &self.s,
            );
            assert!(matches!(r, Response::CardChange { .. }), "{r:?}");
        }
        self.s.test_running(node.id, true);
        (no, node.id)
    }

    fn card(&self, no: u32) -> Card {
        crate::cards::card(&self.s, no).unwrap()
    }

    fn refused(&self, node: i64) -> String {
        self.s
            .store()
            .setting(&refused_key(node))
            .unwrap()
            .unwrap_or_default()
    }
}

fn checked(c: &Card) -> Vec<bool> {
    c.conditions.iter().map(|x| x.checked).collect()
}

#[test]
fn 답_끝의_표시가_조건을_체크하고_검토로_옮긴다() {
    let c = Company::new("done 표시");
    let (no, node) = c.work(&["답을 적었다", "값을 확인했다"]);

    let note = apply(&c.s, node, "하나만 확인했습니다.\n<!-- done: 1 -->", true);
    assert!(note[0].contains("남은 조건"), "{note:?}");
    let card = c.card(no);
    assert_eq!(
        (card.state, checked(&card)),
        (Some(State::Doing), vec![true, false])
    );
    assert_eq!(c.refused(node), "");

    let note = apply(
        &c.s,
        node,
        "다 했습니다.\n<!-- done: 1,2 -->\n<!-- result: 답을 적음 -->",
        true,
    );
    assert!(note[0].contains("검토로 옮겼"), "{note:?}");
    let card = c.card(no);
    assert_eq!(
        (card.state, checked(&card)),
        (Some(State::Review), vec![true, true])
    );
    let log = card.log.join("\n");
    assert!(log.contains(&format!("노드 {node}")), "{log}");

    assert!(apply(&c.s, node, "<!-- done: 1,2 -->", true).is_empty());
    assert_eq!(c.card(no).state, Some(State::Review));
}

#[test]
fn 흉내_낸_표시와_묻는_답과_실패한_턴은_아무것도_바꾸지_않는다() {
    let c = Company::new("done 흉내");
    let (no, node) = c.work(&["답을 적었다"]);
    for answer in [
        "파일의 글:\n```\n<!-- done: 1 -->\n```",
        "보낼 글:\n~~~~\n~~~\n<!-- done: 1 -->",
        "> 다른 에이전트가 적은 글\n> <!-- done: 1 -->",
        "들여 쓴 글:\n\n    <!-- done: 1 -->",
        "`<!-- done: 1 -->` 이렇게 적습니다.",
        "파일에 <!-- done: 1 --> 가 있었습니다.",
        "<!-- done: 1 -->\n둘\n셋\n넷",
    ] {
        assert!(apply(&c.s, node, answer, true).is_empty(), "{answer}");
    }
    assert!(
        apply(&c.s, node, "<!-- done: 1 -->", false).is_empty(),
        "실패한 턴"
    );
    let note = apply(
        &c.s,
        node,
        "이 값이 맞나요?\n<!-- done: 1 -->\n<!-- ask -->",
        true,
    );
    assert!(note[0].contains("묻는 답"), "{note:?}");
    let card = c.card(no);
    assert_eq!(
        (card.state, checked(&card)),
        (Some(State::Doing), vec![false])
    );
}

#[test]
fn 거절은_알림과_다음_메시지에_주고_남의_카드와_닫힌_카드는_건드리지_않는다() {
    let c = Company::new("done 거절");
    let (mine, node) = c.work(&["답을 적었다"]);
    let (other, _) = c.work(&["남의 조건"]);

    let note = apply(&c.s, node, "<!-- done: 2 -->", true);
    assert!(note[0].contains("1부터 1까지"), "{note:?}");
    assert!(c.refused(node).contains("1부터 1까지"));
    apply(&c.s, node, "", false);
    assert!(!c.refused(node).is_empty());
    apply(&c.s, node, "알겠습니다.", true);
    assert_eq!(c.refused(node), "");

    let note = apply(&c.s, node, "<!-- done: 전부 -->", true);
    assert!(note[0].contains("읽지 못했습니다"), "{note:?}");

    apply(&c.s, node, "<!-- done: 1 -->", true);
    assert_eq!(c.card(mine).state, Some(State::Review));
    assert_eq!(checked(&c.card(other)), vec![false], "남의 카드");

    let r = crate::cards::handle(
        &Request::CardMove {
            number: mine,
            to: "취소".into(),
            by: Some("김 대표".into()),
            reason: Some("그만".into()),
            waiting: None,
        },
        &c.s,
    );
    assert!(matches!(r, Response::CardChange { .. }), "{r:?}");
    let note = apply(&c.s, node, "<!-- done: 1 -->", true);
    assert!(note[0].contains("하나로 정할 수 없습니다"), "{note:?}");

    let (none, node) = c.work(&[]);
    let note = apply(&c.s, node, "<!-- done: 1 -->", true);
    assert!(note[0].contains("완료 조건이 없습니다"), "{note:?}");
    assert_eq!(c.card(none).state, Some(State::Waiting));
}

#[test]
fn 거절_까닭을_둔_대화의_설정을_지어도_멈추지_않는다() {
    let c = Company::new("done 설정");
    let (_, node) = c.work(&["답을 적었다"]);
    apply(&c.s, node, "<!-- done: 9 -->", true);
    assert!(!c.refused(node).is_empty());
    c.s.test_running(node, false);
    let company = std::sync::Arc::new(c);
    let other = company.clone();
    let cwd = company._tmp.to_path_buf();
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(other.s.test_turn_note(node, &cwd));
    });
    let note = wait
        .recv_timeout(std::time::Duration::from_secs(60))
        .expect("세션 설정을 짓다 멈췄다");
    assert!(note.contains("done 표시를 Dendra가 받지 않았다"), "{note}");
}
