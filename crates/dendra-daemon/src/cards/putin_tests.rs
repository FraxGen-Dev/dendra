use std::path::{Path, PathBuf};

use dendra_core::paths;
use dendra_core::proto::{Request, Response};
use dendra_core::store::{Store, WorktreeRecord};
use serde_json::Value;

use crate::session::Sessions;

fn git(dir: &Path, args: &[&str]) -> String {
    dendra_core::git::text_in(dir, args)
        .unwrap()
        .trim()
        .to_string()
}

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

struct T {
    s: Sessions,
    code: PathBuf,
    _tmp: crate::scratch::Scratch,
}

fn setup() -> T {
    let tmp = crate::scratch::Scratch::new("회사 자료에 넣기");
    let root = paths::final_path(&tmp).unwrap();
    let repo = root.join(paths::native(r"회사 자료\지식"));
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("template")
            .join("ko"),
        &repo,
    );
    let code = root.join(paths::native(r"상품 자료\문서"));
    std::fs::create_dir_all(&code).unwrap();
    std::fs::write(code.join("안내 글.md"), "처음\n").unwrap();
    for dir in [&repo, &code] {
        crate::scratch::git_repo(
            dir,
            Some("main"),
            &[
                ("user.name", "김 대표"),
                ("user.email", "test@example.invalid"),
                ("core.autocrlf", "false"),
            ],
            &[],
            "처음",
        );
    }
    let data = root.join(paths::native(r"데이터 폴더\Dendra"));
    std::fs::create_dir_all(&data).unwrap();
    let s = Sessions::new(
        Store::open(&data.join("dendra.db")).unwrap(),
        Box::new(dendra_core::adapter::claude::ClaudeAdapter),
        crate::transcript::Backup::new(data.join("transcripts")),
    )
    .with_data(data.clone())
    .with_worktrees(data.join("worktrees"));
    let ask = |r: Request| crate::cards::handle(&r, &s);
    ask(Request::KnowledgeConnect {
        path: repo.to_str().unwrap().into(),
        hr_plan: None,
        anyway: false,
    });
    let r = ask(Request::ServiceAdd {
        name: "상품".into(),
        repo: code.to_str().unwrap().into(),
    });
    assert!(!matches!(r, Response::Error { .. }), "{r:?}");
    T { s, code, _tmp: tmp }
}

impl T {
    fn open_card(&self, title: &str) -> (u32, i64, PathBuf) {
        let ask = |r: Request| crate::cards::handle(&r, &self.s);
        let Response::CardChange { change } = ask(Request::CardNew {
            title: title.into(),
            service: Some("상품".into()),
            feature: None,
            role: None,
            conditions: vec!["됐다".into()],
            body: None,
            requester: None,
        }) else {
            panic!()
        };
        let no = change.cards[0].number;
        let r = ask(Request::CardSession {
            number: no,
            cwd: None,
        });
        let Response::CardSession { node, .. } = r else {
            panic!("{r:?}")
        };
        let w = self.s.store().worktree(node.id).unwrap().unwrap().path;
        (no, node.id, w.into())
    }

    fn done(&self, no: u32) {
        let ask = |r: Request| {
            let got = crate::cards::handle(&r, &self.s);
            assert!(!matches!(got, Response::Error { .. }), "{got:?}");
        };
        ask(Request::CardCheck {
            number: no,
            index: 1,
            undo: false,
            seen: None,
            by: Some("김 대표".into()),
        });
        for (to, by) in [
            ("진행", None),
            ("검토", Some("노드 1")),
            ("완료", Some("김 대표")),
        ] {
            let now = match crate::cards::handle(&Request::CardShow { number: no }, &self.s) {
                Response::Card { card } => card.state_text,
                other => panic!("{other:?}"),
            };
            if now == to {
                continue;
            }
            ask(Request::CardMove {
                number: no,
                to: to.into(),
                by: by.map(str::to_string),
                reason: None,
                waiting: None,
            });
        }
    }

    fn view(&self, no: u32) -> Value {
        super::view(&self.s, no).unwrap()
    }

    fn put(&self, no: u32, v: &Value) -> Response {
        let left: Vec<String> = serde_json::from_value(v["left"].clone()).unwrap();
        super::put(
            &self.s,
            no,
            v["base_id"].as_str().unwrap(),
            v["tip"].as_str().unwrap(),
            &left,
        )
    }
}

fn ok(r: &Response) {
    assert!(matches!(r, Response::CardChange { .. }), "{r:?}");
}

#[test]
fn 끝낸_카드를_넣고_되돌리고_다음_카드는_넣은_것에서_시작한다() {
    let t = setup();
    let (no, node, w) = t.open_card("안내 글 고치기");
    assert_eq!(t.view(no)["state"], "none", "끝내기 전에는 없다");
    std::fs::write(w.join("안내 글.md"), "고침\n").unwrap();
    git(&w, &["add", "-A"]);
    git(&w, &["commit", "-q", "-m", "고침"]);
    std::fs::write(w.join("남은 것.md"), "저장 안 함\n").unwrap();
    assert_eq!(t.view(no)["state"], "none");
    t.done(no);
    assert_eq!(t.s.import_card(&w), None);

    t.s.test_running(node, true);
    let v = t.view(no);
    assert!(v["blocked"].as_str().unwrap().contains("일하는 중"), "{v}");
    let r = t.put(no, &v);
    assert!(matches!(r, Response::Error { .. }), "{r:?}");
    t.s.test_running(node, false);

    let v = t.view(no);
    assert_eq!(v["state"], "ready", "{v}");
    assert_eq!(v["blocked"], Value::Null, "{v}");
    assert_eq!(v["remote"], false);
    assert_eq!(v["left"], serde_json::json!(["남은 것.md"]));
    assert_eq!(v["files"][0]["path"], "안내 글.md");
    assert_eq!(super::waiting(&t.s).unwrap()["cards"][0]["number"], no);
    let mut stale = v.clone();
    stale["left"] = serde_json::json!([]);
    let before = git(&t.code, &["rev-parse", "HEAD"]);
    assert!(matches!(t.put(no, &stale), Response::Error { .. }));
    assert_eq!(git(&t.code, &["rev-parse", "HEAD"]), before);

    ok(&t.put(no, &v));
    assert_eq!(
        std::fs::read_to_string(t.code.join("안내 글.md")).unwrap(),
        "고침\n"
    );
    assert!(!t.code.join("남은 것.md").exists());
    assert_eq!(
        git(&t.code, &["log", "-1", "--format=%an|%s"]),
        "김 대표|카드 001 넣음: 안내 글 고치기"
    );
    let card = match crate::cards::handle(&Request::CardShow { number: no }, &t.s) {
        Response::Card { card } => card,
        other => panic!("{other:?}"),
    };
    let log = card.log.join("\n");
    assert!(
        log.contains("회사 자료에 넣음: 지금부터 회사 원본 폴더에 들어 있다")
            && log.contains("김 대표, 커밋")
            && log.contains("안내 글.md"),
        "{log}"
    );
    let row =
        t.s.store()
            .ledger_list(Some(node), Some(1))
            .unwrap()
            .0
            .remove(0);
    assert_eq!(row.requester, "김 대표");
    let full = t.s.store().ledger_entry(row.id).unwrap().unwrap();
    assert_eq!(full.files[0].path, "안내 글.md");
    assert!(
        super::waiting(&t.s).unwrap()["cards"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let after = t.view(no);
    assert_eq!(after["state"], "in", "{after}");
    assert_eq!(after["why"], Value::Null, "{after}");

    let (next, _, w2) = t.open_card("다음 일");
    assert_eq!(
        std::fs::read_to_string(w2.join("안내 글.md")).unwrap(),
        "고침\n"
    );
    assert_eq!(t.view(next)["state"], "none");

    let found = || match crate::cards::handle(
        &Request::CardFind {
            word: String::new(),
        },
        &t.s,
    ) {
        Response::CardFound { lines } => lines.join("\n"),
        other => panic!("{other:?}"),
    };
    assert!(
        found().contains("회사 원본 폴더에 들어 있음"),
        "{}",
        found()
    );
    ok(&super::seen(&t.s, no, "시험 18개 통과"));
    assert!(
        found().contains("[사람이 확인함: 시험 18개 통과 (김 대표)]"),
        "{}",
        found()
    );
    for bad in ["", "두\n줄", &"가".repeat(201)] {
        assert!(
            matches!(super::seen(&t.s, no, bad), Response::Error { .. }),
            "{bad:?}"
        );
    }

    let merge = after["merge"].as_str().unwrap().to_string();
    assert!(matches!(
        super::undo(&t.s, no, "0000"),
        Response::Error { .. }
    ));
    ok(&super::undo(&t.s, no, &merge));
    assert_eq!(git(&t.code, &["rev-parse", "HEAD"]), before);
    assert!(found().contains("지금 원본에 없음"), "{}", found());
    let v = t.view(no);
    assert_eq!(v["state"], "ready", "{v}");
    ok(&t.put(no, &v));
    assert_eq!(t.view(no)["state"], "in");
}

#[test]
fn 겹치면_먼저_넣은_일을_말한다() {
    let t = setup();
    let change = |title: &str, text: &str| {
        let (no, _, w) = t.open_card(title);
        std::fs::write(w.join("안내 글.md"), text).unwrap();
        git(&w, &["add", "-A"]);
        git(&w, &["commit", "-q", "-m", title]);
        (no, w)
    };
    let (first, w1) = change("먼저", "먼저\n");
    let (second, w2) = change("나중", "나중\n");
    for (no, w) in [(first, &w1), (second, &w2)] {
        t.done(no);
        assert_eq!(t.s.import_card(w), None);
    }
    ok(&t.put(first, &t.view(first)));
    let v = t.view(second);
    assert_eq!(v["state"], "conflict", "{v}");
    assert_eq!(v["conflicts"], serde_json::json!(["안내 글.md"]));
    assert_eq!(v["overlap"][0]["number"], first, "{v}");
    assert_eq!(v["overlap"][0]["title"], "먼저");
    let (third, w3) = change("그다음", "그다음\n");
    t.done(third);
    assert_eq!(t.s.import_card(&w3), None);
    ok(&t.put(third, &t.view(third)));
    let v = t.view(second);
    assert_eq!(v["overlap"].as_array().unwrap().len(), 1, "{v}");
    assert_eq!(v["overlap"][0]["number"], third, "{v}");
}

#[test]
fn 옛_꼴의_작업_폴더를_가진_카드도_넣는다() {
    let t = setup();
    let (no, node, w) = t.open_card("옛 일");
    let root = w.parent().unwrap().to_path_buf();
    let old = root.join("옛 작업");
    git(
        &t.code,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "dendra/옛",
            old.to_str().unwrap(),
        ],
    );
    std::fs::write(old.join("옛 글.md"), "옛\n").unwrap();
    git(&old, &["add", "-A"]);
    git(&old, &["commit", "-q", "-m", "옛"]);
    dendra_core::isolate::forget(&w);
    let was = t.s.store().worktree(node).unwrap().unwrap();
    t.s.store()
        .put_worktree(&WorktreeRecord {
            path: old.display().to_string(),
            branch: "dendra/옛".into(),
            git_id: None,
            ..was
        })
        .unwrap();
    t.done(no);
    let v = t.view(no);
    assert_eq!(
        (v["state"].as_str(), v["blocked"].as_str()),
        (Some("ready"), None),
        "{v}"
    );
    ok(&t.put(no, &v));
    assert_eq!(
        std::fs::read_to_string(t.code.join("옛 글.md")).unwrap(),
        "옛\n"
    );
}

#[test]
fn 직접_합친_일은_원본에_들어_있다고_한다() {
    let t = setup();
    let (no, _, w) = t.open_card("블록 밀기 고치기");
    std::fs::write(w.join("안내 글.md"), "고침\n").unwrap();
    git(&w, &["add", "-A"]);
    git(&w, &["commit", "-q", "-m", "고침"]);
    let (empty, _, _) = t.open_card("계획만 세우기");
    t.done(no);
    assert_eq!(t.s.import_card(&w), None);
    let note = || {
        let (_, next, _) = t.open_card("다음 일");
        dendra_core::personal::done::note(
            dendra_core::lang::Lang::Ko,
            &crate::cards::finished_for(&t.s, next, &Default::default()),
        )
    };
    let before = note();
    assert!(!before.contains("원본 폴더에 들어 있음"), "{before}");
    let branch = git(
        &t.code,
        &[
            "for-each-ref",
            "--format=%(refname:short)",
            "refs/heads/dendra/",
        ],
    );
    let branch = branch
        .lines()
        .find(|b| b.starts_with(&format!("dendra/{no:03}")))
        .unwrap();
    git(&t.code, &["merge", "-q", "--no-edit", branch]);
    t.done(empty);
    let after = note();
    let line = |n: u32| {
        after
            .lines()
            .find(|l| l.contains(&format!("{n:03} ")))
            .unwrap_or_default()
            .to_string()
    };
    assert!(line(no).contains("원본 폴더에 들어 있음]"), "{after}");
    assert!(!line(empty).contains("원본 폴더"), "{after}");
}

#[test]
fn 커밋_제목은_짧게() {
    assert_eq!(super::short_title("블록 밀기\n둘째 줄"), "블록 밀기");
    let long = "가".repeat(80);
    assert_eq!(super::short_title(&long).chars().count(), 51);
}

#[test]
fn 옛_주소로_연_대화가_일하는_폴더를_안다() {
    let t = setup();
    let old = t._tmp.join("옛 자리");
    link(&old, t.code.parent().unwrap());
    let node =
        t.s.store()
            .add_node(&dendra_core::store::NewNode {
                parent_id: None,
                kind: "card".into(),
                title: "카드 001 글 다듬기".into(),
            })
            .unwrap();
    t.s.store()
        .attach_session(node.id, "claude", "s1", old.join("문서").to_str().unwrap())
        .unwrap();
    assert!(!old.join("문서").starts_with(&t.code));
    assert!(super::super::works_in(&t.s, node.id, &t.code));
    assert!(!super::super::works_in(
        &t.s,
        node.id,
        &t._tmp.join("다른 곳")
    ));
    let _ = std::fs::remove_dir(&old).or_else(|_| std::fs::remove_file(&old));
}

fn link(from: &Path, to: &Path) {
    #[cfg(windows)]
    {
        let out = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(from)
            .arg(to)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, from).unwrap();
}
