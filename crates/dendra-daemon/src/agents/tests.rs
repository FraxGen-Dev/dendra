use std::sync::atomic::AtomicUsize;

use dendra_core::adapter::claude::ClaudeAdapter;
use dendra_core::adapter::codex::CodexAdapter;
use dendra_core::agent::Why;
use dendra_core::store::{SETTING_KNOWLEDGE_REPO, Store};

use super::*;
use crate::scratch::Scratch;
use crate::transcript::Backup;

struct World {
    s: Sessions,
    looks: Arc<AtomicUsize>,
    repo: Scratch,
}

fn world(absents: Absents, company: Option<&str>) -> World {
    let repo = Scratch::new("에이전트 둘 회사 저장소");
    if let Some(t) = company {
        let p = repo.join(dendra_core::paths::native(COMPANY_FILE));
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, t).unwrap();
    }
    let store = Store::open_in_memory().unwrap();
    store
        .set_setting(SETTING_KNOWLEDGE_REPO, repo.to_str().unwrap())
        .unwrap();
    let looks = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&looks);
    let s = Sessions::new(
        store,
        Box::new(ClaudeAdapter),
        Backup::new(repo.join("쓰지 않는 사본")),
    )
    .with_codex(
        Box::new(CodexAdapter::default()),
        Box::new(move || {
            seen.fetch_add(1, Ordering::SeqCst);
            absents
        }),
    );
    World { s, looks, repo }
}

fn node(w: &World, provider: &str) -> i64 {
    let st = w.s.store();
    let n = st
        .add_node(&NewNode {
            parent_id: None,
            kind: "request".into(),
            title: "정하기 시험".into(),
        })
        .unwrap();
    let sid = format!("00000000-0000-4000-8000-{:012}", n.id);
    st.attach_session(n.id, provider, &sid, w.repo.to_str().unwrap())
        .unwrap();
    n.id
}

impl World {
    fn review_like(&self, side: &str) -> i64 {
        let n = node(self, "claude");
        let cards = self.repo.join("board").join("cards");
        std::fs::create_dir_all(&cards).unwrap();
        std::fs::write(
            cards.join(format!("{n:03}-검토할 일.md")),
            format!("# 검토할 일\n\n- 상태: 검토\n- 검토 세션: 노드 {n}\n"),
        )
        .unwrap();
        self.s
            .store()
            .set_setting(&format!("review_node:{n}"), &n.to_string())
            .unwrap();
        self.s
            .store()
            .set_setting(&format!("{PICK_KEY}{n}"), side)
            .unwrap();
        n
    }
}

fn reading() -> TurnOptions {
    TurnOptions {
        permission_mode: Some("plan".into()),
        ..TurnOptions::default()
    }
}

fn codex_first() -> String {
    agent::company_text(
        lang::Lang::Ko,
        None,
        &agent::Company {
            default: Some(Side::Codex),
            other_reviews: true,
        },
    )
}

#[test]
fn 옛_데이터의_시작한_대화는_claude로_이어_간다() {
    let w = world([None, None], Some(&codex_first()));
    let n = node(&w, "claude");
    w.s.store().begin_turn(n).unwrap();
    let c = w.s.settle(n, &reading()).unwrap().unwrap();
    assert_eq!((c.side, c.why), (Side::Claude, Why::Going));
    assert_eq!(
        w.s.store().get_node(n).unwrap().unwrap().provider,
        Some("claude".into())
    );
    let n = node(&w, "claude");
    let c = w.s.settle(n, &reading()).unwrap().unwrap();
    assert_eq!((c.side, c.why), (Side::Codex, Why::Company));
    assert_eq!(
        w.s.store().get_node(n).unwrap().unwrap().provider,
        Some("codex".into())
    );
}

#[test]
fn 비용_상한이_있는_사람_없는_실행은_claude가_한다() {
    let w = world([None, None], Some(&codex_first()));
    let n = node(&w, "claude");
    let capped = TurnOptions {
        max_budget_cents: Some(50),
        ..reading()
    };
    let c = w.s.decide(n, &capped).unwrap().unwrap();
    assert_eq!(c.side, Side::Claude);
    assert_eq!(c.instead.unwrap().wanted, Side::Codex);
    let n = node(&w, "codex");
    w.s.store().begin_turn(n).unwrap();
    assert!(w.s.decide(n, &capped).is_err());
    assert!(w.s.auth_to(n, &capped, AuthWant::Inherit).is_err());
    assert_eq!(
        w.s.decide(n, &reading()).unwrap().unwrap().side,
        Side::Codex
    );
}

#[test]
fn 하나뿐이면_그쪽이고_쓸_수_없는_쪽을_골라_두었으면_까닭을_보인다() {
    let w = world([None, Some(Absent::NotInstalled)], Some(&codex_first()));
    let n = node(&w, "claude");
    let c = w.s.decide(n, &reading()).unwrap().unwrap();
    assert_eq!(c.side, Side::Claude);
    let v = view(&w.s, Some(n), None).unwrap();
    assert!(!v.both);
    let model = TurnOptions {
        model: Some("gpt-x".into()),
        ..reading()
    };
    assert!(w.s.decide(n, &model).is_err());
}

#[test]
fn 쓸_수_있는지는_기억해_두고_설치나_로그인_뒤에_다시_본다() {
    let w = world([None, None], None);
    for _ in 0..3 {
        assert!(view(&w.s, None, None).unwrap().both);
    }
    let before = w.looks.load(Ordering::SeqCst);
    assert!(before >= 1);
    forget();
    view(&w.s, None, None).unwrap();
    assert!(w.looks.load(Ordering::SeqCst) > before);
}

#[test]
fn 직원은_회사_설정을_바꾸지_못한다() {
    use dendra_core::hosting::me::{Me, PersonRole, save};
    let data = Scratch::new("직원 데이터 폴더");
    let w = world([None, None], None);
    let s = w.s.with_data(data.to_path_buf());
    let set = AgentsOp::Company {
        default: Some(Side::Codex),
        other_reviews: false,
    };
    save(
        &data,
        &Me {
            role: PersonRole::Staff,
            ..Me::default()
        },
    )
    .unwrap();
    assert!(matches!(handle(&s, &set), Response::Error { .. }));
    assert!(!view(&s, None, None).unwrap().can_set);
    assert!(view(&s, None, None).unwrap().staff);
    assert!(
        !w.repo
            .join(dendra_core::paths::native(COMPANY_FILE))
            .exists()
    );
}

#[test]
fn 에이전트가_하나인_데몬은_고르지_않는다() {
    let s = Sessions::new(
        Store::open_in_memory().unwrap(),
        Box::new(ClaudeAdapter),
        Backup::new(std::env::temp_dir().join("dendra 시험 쓰지 않는 사본")),
    );
    assert_eq!(view(&s, None, None).unwrap(), AgentsView::default());
    let set = AgentsOp::Fresh {
        card: 1,
        side: Side::Codex,
    };
    assert!(matches!(handle(&s, &set), Response::Error { .. }));
}

#[test]
fn 턴_안의_선택_사항은_시작_전_대화의_쪽을_뒤집지_못한다() {
    let w = world([None, None], None);
    let n = w.review_like("codex");
    let model = |m: &str| TurnOptions {
        model: Some(m.into()),
        ..TurnOptions::default()
    };
    let capped = TurnOptions {
        max_budget_cents: Some(50),
        ..TurnOptions::default()
    };
    assert_eq!(
        w.s.decide(n, &TurnOptions::default())
            .unwrap()
            .unwrap()
            .side,
        Side::Codex
    );
    for o in [model("haiku"), model("claude-opus-5-5"), capped.clone()] {
        assert_eq!(w.s.decide(n, &o).unwrap().unwrap().side, Side::Claude);
        assert!(w.s.same_side(n, &o).is_err(), "{o:?}");
    }
    for o in [TurnOptions::default(), model("gpt-6-luna")] {
        w.s.same_side(n, &o).unwrap();
    }
    let n = w.review_like("claude");
    assert!(w.s.same_side(n, &model("gpt-6-luna")).is_err());
    w.s.same_side(n, &capped).unwrap();
    w.s.store().begin_turn(n).unwrap();
    w.s.same_side(n, &model("haiku")).unwrap();
}

#[test]
fn 회사_설정의_인증이_있으면_claude를_쓸_수_있다고_본다() {
    let w = world([Some(Absent::LoggedOut), None], None);
    assert!(!w.s.two_agents());
    let p = w.repo.join(dendra_core::paths::native(
        r"company\session\claude-settings.json",
    ));
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, r#"{"apiKeyHelper": "회사 도구.cmd"}"#).unwrap();
    assert!(w.s.two_agents());
    let w = world([Some(Absent::NotInstalled), None], None);
    let p = w.repo.join(dendra_core::paths::native(
        r"company\session\claude-settings.json",
    ));
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, r#"{"apiKeyHelper": "회사 도구.cmd"}"#).unwrap();
    assert!(!w.s.two_agents());
}

#[test]
fn 자리가_잡힌_노드는_적지_않고_여럿이_엇갈려도_멈추지_않는다() {
    let w = world([None, None], None);
    let n = w.review_like("codex");
    w.s.settle(n, &TurnOptions::default()).unwrap();
    let side = |s: &Sessions| s.store().get_node(n).unwrap().unwrap().provider.unwrap();
    assert_eq!(side(&w.s), "codex");
    let by = || crate::session::RunBy::person();
    let use_ = |side| AgentsOp::Pick {
        node: Some(n),
        card: None,
        side,
    };
    {
        let _held = w.s.hold(n, &by()).unwrap();
        assert!(matches!(
            handle(&w.s, &use_(Some(Side::Claude))),
            Response::Error { .. }
        ));
        let capped = TurnOptions {
            max_budget_cents: Some(50),
            ..TurnOptions::default()
        };
        assert_eq!(w.s.settle(n, &capped).unwrap().unwrap().side, Side::Claude);
        assert_eq!(side(&w.s), "codex");
        let now = view(&w.s, Some(n), None).unwrap().now.unwrap();
        assert!(now.started);
        assert_eq!(now.side, Some(Side::Codex));
        w.s.settle_as(n, &capped, true).unwrap();
        assert_eq!(side(&w.s), "claude");
    }

    let World { s, repo, .. } = w;
    let s = Arc::new(s);
    let (tx, rx) = std::sync::mpsc::channel();
    for who in 0..4 {
        let (s, tx) = (Arc::clone(&s), tx.clone());
        std::thread::spawn(move || {
            for i in 0..60 {
                match who {
                    0 => drop(s.hold(n, &crate::session::RunBy::person())),
                    1 => {
                        let side = [Some(Side::Claude), Some(Side::Codex), None][i % 3];
                        let _ = handle(
                            &s,
                            &AgentsOp::Pick {
                                node: Some(n),
                                card: None,
                                side,
                            },
                        );
                    }
                    2 => drop(s.settle(n, &TurnOptions::default())),
                    _ => drop(view(&s, Some(n), None)),
                }
            }
            let _ = tx.send(());
        });
    }
    for _ in 0..4 {
        rx.recv_timeout(Duration::from_secs(120))
            .expect("잠금이 엇갈려 멈췄다");
    }
    drop(repo);
}
