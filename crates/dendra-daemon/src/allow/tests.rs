use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use dendra_core::adapter::{
    Adapter, Control, Event, EventStream, OpenRequest, Opened, PermissionAnswer, PermissionAsk,
    TurnEnd, TurnOptions,
};
use dendra_core::paths::{final_path, native};
use dendra_core::proto::{Request, Response};
use dendra_core::store::Store;
use serde_json::{Value, json};

use crate::scratch::Scratch;
use crate::session::{Progress, Sessions};
use crate::transcript::Backup;

#[derive(Default)]
struct State {
    ask: Mutex<Option<(String, Value)>>,
    answers: Mutex<Vec<PermissionAnswer>>,
}

struct Agent(Arc<State>);
struct Ctl(Arc<State>);
struct Script(Arc<State>, usize);

impl Adapter for Agent {
    fn provider(&self) -> &'static str {
        "claude"
    }
    fn fixes_session_id(&self) -> bool {
        false
    }
    fn open(&self, _req: &OpenRequest<'_>) -> Result<Opened, String> {
        self.0.answers.lock().unwrap().clear();
        Ok(Opened {
            control: Arc::new(Ctl(Arc::clone(&self.0))),
            events: Box::new(Script(Arc::clone(&self.0), 0)),
        })
    }
}

impl Control for Ctl {
    fn pid(&self) -> u32 {
        1
    }
    fn send(&self, _: &str) -> io::Result<()> {
        Ok(())
    }
    fn interrupt(&self) -> io::Result<()> {
        Ok(())
    }
    fn close_input(&self) {}
    fn wait_exit(&self, _: std::time::Duration) -> bool {
        true
    }
    fn kill_tree(&self) -> io::Result<()> {
        Ok(())
    }
    fn stderr_tail(&self) -> String {
        String::new()
    }
    fn answer_permission(&self, _: &str, answer: &PermissionAnswer) -> io::Result<()> {
        self.0.answers.lock().unwrap().push(answer.clone());
        Ok(())
    }
}

impl EventStream for Script {
    fn next_event(&mut self) -> io::Result<Option<Event>> {
        self.1 += 1;
        Ok(Some(match self.1 {
            1 => Event::Init {
                session_id: "S".into(),
            },
            2 => {
                let Some((tool, input)) = self.0.ask.lock().unwrap().clone() else {
                    return self.next_event();
                };
                Event::Permission(PermissionAsk {
                    request_id: "req-1".into(),
                    tool,
                    input,
                    tool_use_id: Some("t1".into()),
                    description: None,
                })
            }
            3 => {
                let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
                while self.0.ask.lock().unwrap().is_some()
                    && self.0.answers.lock().unwrap().is_empty()
                    && std::time::Instant::now() < until
                {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Event::TurnEnd(TurnEnd {
                    outcome: "completed".into(),
                    subtype: "success".into(),
                    is_error: false,
                    text: "끝".into(),
                    cost_usd: None,
                    duration_ms: None,
                    usage: None,
                    denied: Vec::new(),
                })
            }
            _ => return Ok(None),
        }))
    }
}

pub(super) fn git(dir: &Path, args: &[&str]) -> String {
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
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to.join(e.file_name()));
        } else {
            std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
    }
}

fn init_repo(dir: &Path) {
    crate::scratch::git_repo(
        dir,
        Some("main"),
        &[
            ("user.name", "시험 사용자"),
            ("user.email", "test@example.invalid"),
        ],
        &[],
        "처음",
    );
}

pub(super) struct Env {
    pub knowledge: PathBuf,
    pub service: PathBuf,
    pub data: PathBuf,
    pub s: Arc<Sessions>,
    state: Arc<State>,
    pub node: i64,
    pub work: PathBuf,
    _t: Scratch,
}

pub(super) fn env(name: &str) -> Env {
    let tmp = Scratch::new(&format!("묻지 않기 {name}"));
    let top = final_path(&tmp).unwrap();
    let knowledge = top.join(native(r"회사 자료\지식 저장소"));
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("template")
            .join("ko"),
        &knowledge,
    );
    init_repo(&knowledge);
    let service = top.join(native(r"서비스 코드\가게"));
    std::fs::create_dir_all(service.join("src")).unwrap();
    std::fs::write(service.join("src").join("main.txt"), "안녕\n").unwrap();
    init_repo(&service);
    let data = top.join(native(r"데이터 폴더\Dendra"));
    std::fs::create_dir_all(&data).unwrap();
    let state = Arc::new(State::default());
    let s = Arc::new(
        Sessions::new(
            Store::open(&data.join("dendra.db")).unwrap(),
            Box::new(Agent(Arc::clone(&state))),
            Backup::new(data.join("transcripts")),
        )
        .with_worktrees(data.join("worktrees"))
        .with_data(data.clone())
        .with_user_home(dendra_core::personal::scan::Home::at(&top.join("집"))),
    );
    let ok = |req: Request| {
        let r = crate::cards::handle(&req, &s);
        assert!(!matches!(r, Response::Error { .. }), "{req:?}: {r:?}");
        r
    };
    ok(Request::KnowledgeConnect {
        path: knowledge.to_str().unwrap().into(),
        hr_plan: None,
        anyway: false,
    });
    ok(Request::ServiceAdd {
        name: "가게".into(),
        repo: service.to_str().unwrap().into(),
    });
    ok(Request::CardNew {
        title: "인사 바꾸기".into(),
        service: Some("가게".into()),
        feature: None,
        role: None,
        conditions: vec!["인사가 바뀌었다".into()],
        body: None,
        requester: Some("대표".into()),
    });
    let Response::CardSession { node, .. } = ok(Request::CardSession {
        number: 1,
        cwd: None,
    }) else {
        panic!()
    };
    let work = final_path(Path::new(node.cwd.as_deref().unwrap())).unwrap();
    Env {
        knowledge,
        service,
        data,
        s,
        state,
        node: node.id,
        work,
        _t: tmp,
    }
}

impl Env {
    fn ask(&self, tool: &str, input: Value) -> (Option<crate::words::Asked>, PermissionAnswer) {
        *self.state.ask.lock().unwrap() = Some((tool.into(), input));
        let asked = Mutex::new(None);
        let s = Arc::clone(&self.s);
        let node = self.node;
        self.s
            .send_asking(node, "해 줘", &TurnOptions::default(), &|p| {
                if let Progress::Permission(a) = p {
                    s.answer_permission(node, &a.id, false, false).unwrap();
                    *asked.lock().unwrap() = Some(*a);
                }
            })
            .unwrap();
        let answer = self.state.answers.lock().unwrap()[0].clone();
        (asked.into_inner().unwrap(), answer)
    }

    fn reads(&self, node: i64, input: &Value) -> bool {
        crate::allow::auto_read(
            &self.s,
            node,
            "Read",
            input,
            &self.work,
            dendra_core::lang::Lang::Ko,
        ) == crate::allow::Auto::Allow
    }

    fn log(&self) -> Vec<Value> {
        std::fs::read_to_string(self.data.join(crate::session::PERMISSION_LOG))
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }
}

#[test]
fn 회사_파일과_서비스_원본_읽기는_묻지_않는다() {
    let e = env("읽기");
    for path in [
        e.knowledge.join("board").join("flow.md"),
        e.service.join("src").join("main.txt"),
    ] {
        let input = json!({"file_path": path.to_str().unwrap()});
        let (asked, answer) = e.ask("Read", input.clone());
        assert!(asked.is_none(), "{path:?}: {asked:?}");
        assert_eq!(answer, PermissionAnswer::Allow { input });
    }
    let log = e.log();
    assert_eq!(log.len(), 2);
    assert_eq!(log[1]["by"], "Dendra");
    assert_eq!(log[1]["answer"], "허락");
    let input = json!({"pattern": "안녕", "path": e.service.to_str().unwrap()});
    assert!(e.ask("Grep", input).0.is_none());
}

#[test]
fn 밖과_비밀과_데이터_폴더는_지금처럼_묻는다() {
    let e = env("거절");
    std::fs::write(e.service.join(".env"), "A=1").unwrap();
    let outside = e.data.parent().unwrap().parent().unwrap().join("밖.txt");
    std::fs::write(&outside, "밖").unwrap();
    for (tool, path) in [
        ("Read", outside.clone()),
        ("Read", e.service.join(".env")),
        ("Read", e.service.join(".git").join("config")),
        ("Read", e.data.join("dendra.db")),
        ("Grep", e.service.clone()),
    ] {
        let key = if tool == "Read" { "file_path" } else { "path" };
        let mut input = json!({ key: path.to_str().unwrap() });
        if tool == "Grep" {
            input["pattern"] = json!("A");
        }
        let (asked, answer) = e.ask(tool, input);
        assert!(asked.is_some(), "{path:?}");
        assert!(matches!(answer, PermissionAnswer::Deny { .. }), "{path:?}");
    }
    let input = json!({"file_path": e.service.join("src").join("main.txt").to_str().unwrap(), "content": "x"});
    assert!(e.ask("Write", input).0.is_some());
}

#[test]
fn 찾기는_읽어도_되는_작업_폴더의_문서만_붙인다() {
    let e = env("문서 찾기");
    std::fs::create_dir_all(e.service.join("초안")).unwrap();
    std::fs::write(
        e.service.join("초안").join("배포 순서.md"),
        "# 배포\n- 재고 마이너스 수정은 29일에 나간다\n",
    )
    .unwrap();
    std::fs::write(e.service.join("계정.md"), "- 재고 마이너스 담당 암호\n").unwrap();
    git(&e.service, &["add", "-A"]);
    git(&e.service, &["commit", "-m", "문서"]);
    let words = ["재고 마이너스".to_string()];
    let look = |node| crate::papers::lines(&e.s, &e.knowledge, node, &words).join("\n");
    let mine = look(Some(e.node));
    assert!(mine.contains("초안/배포 순서.md"), "{mine}");
    assert!(
        mine.contains("재고 마이너스 수정은 29일에 나간다"),
        "{mine}"
    );
    assert!(!mine.contains("계정"), "{mine}");
    assert!(look(None).contains("29일에 나간다"));
    let other =
        e.s.store()
            .add_node(&dendra_core::store::NewNode {
                parent_id: None,
                kind: "card".into(),
                title: "다른 일".into(),
            })
            .unwrap();
    assert_eq!(look(Some(other.id)), "");
    std::fs::remove_file(e.service.join("초안").join("배포 순서.md")).unwrap();
    assert_eq!(look(Some(e.node)), "");
    git(&e.service, &["checkout", "--", "."]);
    assert_ne!(look(Some(e.node)), "");
    let settings = e.knowledge.join("company").join("session");
    std::fs::write(
        settings.join("claude-settings.json"),
        r#"{"permissions":{"deny":["Read(//c/x/**)"]}}"#,
    )
    .unwrap();
    git(&e.knowledge, &["add", "-A"]);
    git(&e.knowledge, &["commit", "-m", "막음"]);
    assert_eq!(look(Some(e.node)), "");
    assert_eq!(look(None), "");
}

#[test]
fn 다른_노드는_서비스_원본을_묻는다() {
    let e = env("다른 노드");
    let path = e.service.join("src").join("main.txt");
    let input = json!({"file_path": path.to_str().unwrap()});
    assert!(e.reads(e.node, &input));
    let other =
        e.s.store()
            .add_node(&dendra_core::store::NewNode {
                parent_id: None,
                kind: "card".into(),
                title: "다른 일".into(),
            })
            .unwrap();
    assert!(!e.reads(other.id, &input));
    let flow = e.knowledge.join("board").join("flow.md");
    let input = json!({"file_path": flow.to_str().unwrap()});
    assert!(e.reads(other.id, &input));
}

#[test]
fn 카드_195_답할_사람이_없어도_원본은_읽고_나머지는_거절한다() {
    let e = env("명령줄 읽기");
    std::fs::write(e.service.join(".env"), "A=1").unwrap();
    let send = |tool: &str, input: Value| {
        *e.state.ask.lock().unwrap() = Some((tool.into(), input));
        e.s.send_with(e.node, "해 줘", &TurnOptions::default(), &|p| {
            assert!(!matches!(p, Progress::Permission(_)));
        })
        .unwrap();
        e.state.answers.lock().unwrap()[0].clone()
    };
    let main = e.service.join("src").join("main.txt");
    let input = json!({"file_path": main.to_str().unwrap()});
    assert_eq!(
        send("Read", input.clone()),
        PermissionAnswer::Allow {
            input: input.clone()
        }
    );
    for (tool, input) in [
        (
            "Read",
            json!({"file_path": e.service.join(".env").to_str().unwrap()}),
        ),
        (
            "Read",
            json!({"file_path": e.data.join("dendra.db").to_str().unwrap()}),
        ),
        (
            "Write",
            json!({"file_path": main.to_str().unwrap(), "content": "x"}),
        ),
        ("Bash", json!({"command": "ls"})),
    ] {
        let a = send(tool, input.clone());
        assert!(matches!(a, PermissionAnswer::Deny { .. }), "{tool} {input}");
    }
}

#[test]
fn 카드_195_서비스_없는_카드는_원본을_읽고_옛_작업_폴더는_뒤처진_것을_안다() {
    let e = env("서비스 없는 일");
    let main = json!({"file_path": e.service.join("src").join("main.txt").to_str().unwrap()});
    let made = crate::cards::handle(
        &Request::CardNew {
            title: "회사 일".into(),
            service: None,
            feature: None,
            role: None,
            conditions: vec!["끝".into()],
            body: None,
            requester: Some("대표".into()),
        },
        &e.s,
    );
    assert!(!matches!(made, Response::Error { .. }), "{made:?}");
    let cwd = Some(e.knowledge.to_str().unwrap().to_string());
    let Response::CardSession { node, .. } =
        crate::cards::handle(&Request::CardSession { number: 2, cwd }, &e.s)
    else {
        panic!()
    };
    assert!(e.reads(node.id, &main));
    std::fs::write(e.work.join("메모.md"), "값").unwrap();
    let far = json!({"file_path": e.work.join("메모.md").to_str().unwrap()});
    assert!(!e.reads(node.id, &far));

    assert_eq!(crate::cards::behind(&e.s, e.node), None);
    std::fs::write(e.service.join("src").join("main.txt"), "새 인사\n").unwrap();
    git(&e.service, &["add", "-A"]);
    git(&e.service, &["commit", "-m", "바꿈"]);
    let (at, n) = crate::cards::behind(&e.s, e.node).unwrap();
    assert_eq!((Path::new(&at), n), (e.service.as_path(), 1));
}

#[test]
fn 같은_서비스의_다른_카드_결과는_묻지_않는다() {
    let e = env("다른 카드 결과");
    let ok = |req: Request| {
        let r = crate::cards::handle(&req, &e.s);
        assert!(!matches!(r, Response::Error { .. }), "{req:?}: {r:?}");
        r
    };
    let other_service = e.service.parent().unwrap().join("다른 곳");
    std::fs::create_dir_all(&other_service).unwrap();
    std::fs::write(other_service.join("a.txt"), "a").unwrap();
    init_repo(&other_service);
    ok(Request::ServiceAdd {
        name: "다른".into(),
        repo: other_service.to_str().unwrap().into(),
    });
    let work = |number: u32, service: &str| {
        ok(Request::CardNew {
            title: format!("일 {number}"),
            service: Some(service.into()),
            feature: None,
            role: None,
            conditions: vec!["끝".into()],
            body: None,
            requester: Some("대표".into()),
        });
        let Response::CardSession { node, .. } = ok(Request::CardSession { number, cwd: None })
        else {
            panic!()
        };
        let dir = final_path(Path::new(node.cwd.as_deref().unwrap())).unwrap();
        std::fs::write(dir.join("결과 메모.md"), "값").unwrap();
        dir
    };
    let same = work(2, "가게");
    let far = work(3, "다른");
    let read = |p: PathBuf| e.ask("Read", json!({"file_path": p.to_str().unwrap()})).0;
    assert!(read(same.join("결과 메모.md")).is_none());
    assert!(
        e.ask(
            "Glob",
            json!({"pattern": "**/*.md", "path": same.parent().unwrap().to_str().unwrap()})
        )
        .0
        .is_none()
    );
    assert!(read(far.join("결과 메모.md")).is_some());
    assert!(read(e.data.join("dendra.db")).is_some());
    let (scope, cwd) = crate::allow::table_scope(&e.s, e.node).unwrap();
    assert!(
        scope
            .open(same.join("결과 메모.md").to_str().unwrap(), &cwd)
            .is_ok()
    );
    assert!(
        scope
            .open(far.join("결과 메모.md").to_str().unwrap(), &cwd)
            .is_err()
    );
}

#[test]
fn 데이터_폴더를_품은_찾기는_묻지_않고_거절한다() {
    let e = env("품은 찾기");
    let top = e.data.parent().unwrap().parent().unwrap().to_path_buf();
    for (tool, input) in [
        (
            "Grep",
            json!({"pattern": "가나", "path": top.to_str().unwrap()}),
        ),
        (
            "Glob",
            json!({"pattern": "**/*{견적,RFP}*", "path": e.data.parent().unwrap().to_str().unwrap()}),
        ),
        (
            "Grep",
            json!({"pattern": "R01|규격", "path": e.data.to_str().unwrap()}),
        ),
    ] {
        let (asked, answer) = e.ask(tool, input);
        assert!(asked.is_none(), "{tool}: {asked:?}");
        let PermissionAnswer::Deny { message } = answer else {
            panic!("{answer:?}")
        };
        for has in [&e.knowledge, &e.service, &e.work] {
            let has = final_path(has).unwrap();
            assert!(message.contains(has.to_str().unwrap()), "{message}");
        }
        assert!(!message.contains("dendra.db"), "{message}");
        e.state.answers.lock().unwrap().clear();
    }
    assert!(
        e.log()
            .iter()
            .all(|l| l["answer"] == "거절" && l["by"] == "Dendra")
    );
    for (tool, input) in [
        (
            "Grep",
            json!({"pattern": "a", "path": top.to_str().unwrap(), "glob": "../**"}),
        ),
        (
            "Read",
            json!({"file_path": e.data.join("dendra.db").to_str().unwrap()}),
        ),
        (
            "Grep",
            json!({"pattern": "a", "path": e.service.to_str().unwrap(), "glob": "C:/**"}),
        ),
    ] {
        assert!(e.ask(tool, input).0.is_some());
        e.state.answers.lock().unwrap().clear();
    }
    let settings = e
        .knowledge
        .join("company")
        .join("session")
        .join(dendra_core::personal::company::CLAUDE_SETTINGS);
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    std::fs::write(&settings, r#"{"permissions":{"ask":["Grep"]}}"#).unwrap();
    let (asked, _) = e.ask(
        "Grep",
        json!({"pattern": "a", "path": top.to_str().unwrap()}),
    );
    assert!(asked.is_some());
}

#[test]
fn 끝낸_카드의_초안은_서비스가_달라도_읽는다() {
    let e = env("끝낸 초안");
    let ok = |req: Request| {
        let r = crate::cards::handle(&req, &e.s);
        assert!(!matches!(r, Response::Error { .. }), "{req:?}: {r:?}");
        r
    };
    let other_service = e.service.parent().unwrap().join("다른 곳");
    std::fs::create_dir_all(&other_service).unwrap();
    std::fs::write(other_service.join("a.txt"), "a").unwrap();
    init_repo(&other_service);
    ok(Request::ServiceAdd {
        name: "다른".into(),
        repo: other_service.to_str().unwrap().into(),
    });
    ok(Request::CardNew {
        title: "RFP 검토".into(),
        service: Some("다른".into()),
        feature: None,
        role: None,
        conditions: vec!["끝".into()],
        body: None,
        requester: Some("대표".into()),
    });
    let Response::CardSession { node, .. } = ok(Request::CardSession {
        number: 2,
        cwd: None,
    }) else {
        panic!()
    };
    let far = final_path(Path::new(node.cwd.as_deref().unwrap())).unwrap();
    std::fs::create_dir_all(far.join("drafts")).unwrap();
    let draft = far.join("drafts").join("RFP_검토.md");
    std::fs::write(&draft, "값").unwrap();
    std::fs::write(far.join("drafts").join(".env"), "KEY=1").unwrap();
    std::fs::write(far.join("drafts").join("이어진.md"), "값").unwrap();
    std::fs::hard_link(far.join("drafts").join("이어진.md"), far.join("겉.md")).unwrap();
    std::fs::write(far.join("밖.md"), "값").unwrap();
    let read = |p: &Path| json!({"file_path": p.to_str().unwrap()});
    assert!(!e.reads(e.node, &read(&draft)), "끝나기 전");
    ok(Request::CardCheck {
        number: 2,
        index: 1,
        undo: false,
        seen: None,
        by: Some("대표".into()),
    });
    for to in ["진행", "검토", "완료"] {
        ok(Request::CardMove {
            number: 2,
            to: to.into(),
            by: Some(
                if to == "완료" {
                    "확인한 사람"
                } else {
                    "대표"
                }
                .into(),
            ),
            reason: None,
            waiting: None,
        });
    }
    assert!(e.reads(e.node, &read(&draft)));
    for p in [
        far.join("밖.md"),
        far.join("drafts").join(".env"),
        far.join("drafts").join("이어진.md"),
        far.join("drafts").join("..").join("밖.md"),
    ] {
        assert!(!e.reads(e.node, &read(&p)), "{p:?}");
    }
    let (asked, _) = e.ask(
        "Grep",
        json!({"pattern": "값", "path": far.join("drafts").to_str().unwrap()}),
    );
    assert!(asked.is_some());
}

fn save(e: &Env, node: Option<i64>, message: &str) -> Response {
    crate::cards::handle(
        &Request::CardSave {
            message: message.into(),
            node,
        },
        &e.s,
    )
}

fn refused(e: &Env, node: Option<i64>, part: &str) {
    let head = git(&e.work, &["rev-parse", "HEAD"]);
    match save(e, node, "고침") {
        Response::Error { message } => assert!(message.contains(part), "{message}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(git(&e.work, &["rev-parse", "HEAD"]), head, "{part}");
}

#[test]
fn 저장은_자기_카드_작업_폴더의_파일을_한_줄_말로_커밋한다() {
    let e = env("저장");
    std::fs::write(e.work.join("src").join("main.txt"), "반가워\n").unwrap();
    std::fs::write(e.work.join("새 파일.txt"), "새").unwrap();
    std::fs::write(e.work.join(".env"), "A=1").unwrap();
    std::fs::write(e.work.join("큰 것.bin"), vec![0u8; 6 * 1024 * 1024]).unwrap();
    let main = git(&e.service, &["rev-parse", "main"]);
    let r = save(&e, Some(e.node), "  인사를\n바꿈\u{7}  ");
    let Response::CardChange { change } = r else {
        panic!("{r:?}")
    };
    assert!(change.commit.is_some(), "{change:?}");
    assert!(change.notices[0].contains(".env"), "{change:?}");
    assert!(change.notices[0].contains("큰 것.bin"), "{change:?}");
    assert_eq!(
        git(&e.work, &["log", "-1", "--format=%s"]),
        "카드 001: 인사를 바꿈"
    );
    let left = dendra_core::worktree::uncommitted(&e.work).unwrap();
    assert_eq!(left.len(), 2, "{left:?}");
    assert_eq!(git(&e.service, &["rev-parse", "main"]), main);
    let r = save(&e, Some(e.node), "또");
    assert!(
        matches!(&r, Response::CardChange { change } if change.commit.is_none()),
        "{r:?}"
    );
}

#[test]
fn 저장은_턴_밖과_다른_카드와_검토_세션과_다른_브랜치에서_거절한다() {
    let e = env("저장 거절");
    std::fs::write(e.work.join("새 파일.txt"), "새").unwrap();
    refused(&e, None, "에이전트가 일하는 중에만");
    let other =
        e.s.store()
            .add_node(&dendra_core::store::NewNode {
                parent_id: None,
                kind: "card".into(),
                title: "다른 일".into(),
            })
            .unwrap();
    e.s.store()
        .attach_session(other.id, "claude", "O", e.work.to_str().unwrap())
        .unwrap();
    refused(&e, Some(other.id), "하나를 정하지 못했습니다");
    let ok = |req: Request| {
        let r = crate::cards::handle(&req, &e.s);
        assert!(!matches!(r, Response::Error { .. }), "{req:?}: {r:?}");
        r
    };
    ok(Request::CardNew {
        title: "둘째".into(),
        service: Some("가게".into()),
        feature: None,
        role: None,
        conditions: vec!["됐다".into()],
        body: None,
        requester: Some("대표".into()),
    });
    let Response::CardSession { node: second, .. } = ok(Request::CardSession {
        number: 2,
        cwd: None,
    }) else {
        panic!()
    };
    let head = git(&e.work, &["rev-parse", "HEAD"]);
    let r = save(&e, Some(second.id), "남의 것");
    assert!(
        matches!(&r, Response::CardChange { change } if change.commit.is_none()),
        "{r:?}"
    );
    assert_eq!(git(&e.work, &["rev-parse", "HEAD"]), head);
    ok(Request::CardCheck {
        number: 1,
        index: 1,
        undo: false,
        seen: None,
        by: Some("대표".into()),
    });
    ok(Request::CardMove {
        number: 1,
        to: "진행".into(),
        by: Some("대표".into()),
        reason: None,
        waiting: None,
    });
    ok(Request::CardMove {
        number: 1,
        to: "검토".into(),
        by: Some("대표".into()),
        reason: None,
        waiting: None,
    });
    let Response::CardSession { node: reviewer, .. } = ok(Request::CardReview {
        number: 1,
        fresh: false,
        role: None,
    }) else {
        panic!()
    };
    refused(&e, Some(reviewer.id), "검토 세션");
    assert_eq!(crate::always::service_of(&e.s, reviewer.id, &e.work), None);
    git(&e.work, &["checkout", "-q", "-b", "master"]);
    refused(&e, Some(e.node), "브랜치");
}

#[test]
fn 저장은_회사가_커밋을_막게_해_두었으면_거절한다() {
    let e = env("저장 회사 규칙");
    std::fs::write(e.work.join("새 파일.txt"), "새").unwrap();
    let set = e
        .knowledge
        .join(native(r"company\session\claude-settings.json"));
    std::fs::create_dir_all(set.parent().unwrap()).unwrap();
    std::fs::write(&set, r#"{"permissions": {"deny": ["Bash(git commit *)"]}}"#).unwrap();
    refused(&e, Some(e.node), "회사 설정");
}

#[test]
fn 저장_요청의_노드는_데몬만_정하고_사람_없는_턴은_거절한다() {
    let e = env("저장 턴");
    let ask = Request::CardSave {
        message: "x".into(),
        node: Some(999),
    };
    let got = crate::in_turn::guard(&ask, &e.s, Some(&[])).unwrap();
    assert_eq!(
        got,
        Some(Request::CardSave {
            message: "x".into(),
            node: None
        })
    );
    assert!(crate::in_turn::guard(&ask, &e.s, None).is_err());
    let got = crate::in_turn::guard(&ask, &e.s, Some(&[e.node])).unwrap();
    assert_eq!(
        got,
        Some(Request::CardSave {
            message: "x".into(),
            node: Some(e.node)
        })
    );
    let by = crate::session::RunBy {
        cause: "schedule",
        ..crate::session::RunBy::person()
    };
    let _held = e.s.hold(e.node, &by).unwrap();
    let why = crate::in_turn::guard(&ask, &e.s, Some(&[e.node])).unwrap_err();
    assert!(why.contains("사람 없이"), "{why}");
}

fn table(e: &Env, node: Option<i64>, file: &str) -> Response {
    crate::table::handle(
        &e.s,
        file,
        &dendra_core::table::Spec {
            sum: vec!["금액".into()],
            ..Default::default()
        },
        None,
        node,
    )
}

#[test]
fn 턴_안의_표_셈하기는_허락한_자리의_파일만_연다() {
    let e = env("표");
    let csv = "지점,금액\n강남,1\n홍대,2\n";
    std::fs::write(e.work.join("주문 표.csv"), csv).unwrap();
    std::fs::write(e.service.join("src").join("원본.csv"), csv).unwrap();
    std::fs::write(e.knowledge.join("회사.csv"), csv).unwrap();
    for ok in [
        "주문 표.csv".to_string(),
        e.service.join("src").join("원본.csv").display().to_string(),
        e.knowledge.join("회사.csv").display().to_string(),
    ] {
        match table(&e, Some(e.node), &ok) {
            Response::Table { text } => assert!(text.contains("합(금액)\n3\n"), "{text}"),
            other => panic!("{ok}: {other:?}"),
        }
    }
    let outside = e.data.parent().unwrap().parent().unwrap().join("밖.csv");
    std::fs::write(&outside, csv).unwrap();
    std::fs::write(e.work.join(".env"), csv).unwrap();
    let refused = [
        outside.display().to_string(),
        e.data.join("dendra.db").display().to_string(),
        ".env".into(),
        r"..\..\..\..\dendra.db".into(),
        format!(r"\\localhost\C$\{}", &outside.display().to_string()[3..]),
        format!(r"\\?\{}", outside.display()),
        "주문 표.csv:stream".into(),
        "NUL".into(),
        "없는 파일.csv".into(),
    ];
    for bad in &refused {
        match table(&e, Some(e.node), bad) {
            Response::Error { message } => {
                assert!(
                    message.contains("읽을 수 있는 파일이 아닙니다"),
                    "{bad}: {message}"
                )
            }
            other => panic!("{bad}: {other:?}"),
        }
    }
    assert!(matches!(
        table(&e, Some(999), "주문 표.csv"),
        Response::Error { .. }
    ));
    let set = e
        .knowledge
        .join(native(r"company\session\claude-settings.json"));
    std::fs::create_dir_all(set.parent().unwrap()).unwrap();
    std::fs::write(&set, r#"{"permissions": {"deny": ["Read(secret/**)"]}}"#).unwrap();
    assert!(matches!(
        table(&e, Some(e.node), "주문 표.csv"),
        Response::Error { .. }
    ));
    assert!(matches!(
        table(&e, None, &outside.display().to_string()),
        Response::Table { .. }
    ));
}

#[test]
fn 표_요청의_자리와_노드는_데몬이_정한다() {
    let e = env("표 문");
    let ask = Request::Table {
        file: "a.csv".into(),
        spec: Default::default(),
        cwd: Some(r"C:\".into()),
        node: Some(999),
    };
    let fixed = |cwd: Option<&str>, node| Request::Table {
        file: "a.csv".into(),
        spec: Default::default(),
        cwd: cwd.map(String::from),
        node,
    };
    let got = crate::in_turn::guard(&ask, &e.s, Some(&[e.node])).unwrap();
    assert_eq!(got, Some(fixed(None, Some(e.node))));
    let got = crate::in_turn::guard(&ask, &e.s, Some(&[])).unwrap();
    assert_eq!(got, Some(fixed(Some(r"C:\"), None)));
    assert!(crate::in_turn::guard(&ask, &e.s, None).is_err());
}

#[test]
fn 앞으로_묻지_않기는_카드_작업_폴더의_서비스에서만_내놓는다() {
    let e = env("다시 안 물음");
    assert_eq!(
        crate::always::service_of(&e.s, e.node, &e.work).as_deref(),
        Some("가게")
    );
    for (node, at) in [(e.node, &e.service), (e.node, &e.knowledge), (999, &e.work)] {
        assert_eq!(crate::always::service_of(&e.s, node, at), None, "{at:?}");
    }
    let set = e
        .knowledge
        .join(native(r"company\session\claude-settings.json"));
    std::fs::create_dir_all(set.parent().unwrap()).unwrap();
    std::fs::write(&set, r#"{"permissions": {"ask": ["PowerShell(npm *)"]}}"#).unwrap();
    assert_eq!(crate::always::service_of(&e.s, e.node, &e.work), None);
}

#[test]
fn 낮은_수준이_아닌_시험_턴에는_셸_명령에도_셋째_고르기가_없다() {
    let e = env("셋째 없음");
    let (asked, _) = e.ask("PowerShell", serde_json::json!({ "command": "npm test" }));
    assert!(!asked.expect("물어야 한다").always);
}

#[test]
fn 앞으로_묻지_않기를_누른_명령만_다시_묻지_않는다() {
    let e = env("다시 실행");
    let go = |command: &str, service: Option<&str>, allow: bool, keep: bool| {
        e.state.answers.lock().unwrap().clear();
        let control: Arc<dyn Control> = Arc::new(Ctl(Arc::clone(&e.state)));
        let asked = Mutex::new(None);
        e.s.ask_person(
            e.node,
            &control,
            PermissionAsk {
                request_id: "req-1".into(),
                tool: "PowerShell".into(),
                input: json!({ "command": command }),
                tool_use_id: None,
                description: None,
            },
            true,
            (&e.work, service, &[]),
            &|p| {
                if let Progress::Permission(a) = p {
                    e.s.answer_permission(e.node, &a.id, allow, keep).unwrap();
                    *asked.lock().unwrap() = Some(a.always);
                }
            },
        );
        let answer = e.state.answers.lock().unwrap()[0].clone();
        (asked.into_inner().unwrap(), answer)
    };
    let allowed = |a: &PermissionAnswer| matches!(a, PermissionAnswer::Allow { .. });
    assert_eq!(go("npm test", Some("가게"), true, false).0, Some(true));
    assert_eq!(go("npm test", Some("가게"), false, true).0, Some(true));
    assert_eq!(go("npm test", Some("가게"), true, true).0, Some(true));
    let (asked, answer) = go("npm test", Some("가게"), false, false);
    assert!(asked.is_none() && allowed(&answer), "{asked:?}");
    assert_eq!(go("npm test -u", Some("가게"), false, false).0, Some(true));
    assert_eq!(go("npm test", Some("다른"), false, false).0, Some(true));
    assert_eq!(go("npm test", None, false, false).0, Some(false));
    assert_eq!(
        go("npm test; npm run x", Some("가게"), true, true).0,
        Some(false)
    );
    assert_eq!(
        go("npm test; npm run x", Some("가게"), false, false).0,
        Some(false)
    );
    e.s.test_left(e.node);
    let (asked, answer) = go("npm test", Some("가게"), true, true);
    assert!(asked.is_none() && allowed(&answer), "{asked:?}");
    for (command, service) in [
        ("npm test -u", Some("가게")),
        ("npm test", Some("다른")),
        ("npm test", None),
    ] {
        let (asked, answer) = go(command, service, true, true);
        assert!(asked.is_none() && !allowed(&answer), "{command}");
    }
    e.s.test_running(e.node, false);
    let saved = crate::always::list(&e.s.store()).unwrap();
    assert_eq!(saved.len(), 1, "{saved:?}");
    assert!(
        e.log()
            .iter()
            .any(|l| l.to_string().contains("앞으로 묻지 않기로 한 명령")),
        "{:?}",
        e.log()
    );
}

#[test]
fn 카드_212_이_카드의_임시_폴더는_읽어도_묻지_않는다() {
    let e = env("임시 폴더");
    let data = final_path(&e.data).unwrap();
    let rel = final_path(&e.work)
        .unwrap()
        .strip_prefix(data.join("worktrees"))
        .unwrap()
        .to_path_buf();
    let own = data.join("low-tmp").join(&rel);
    let other = own.with_file_name("999-다른-카드");
    for d in [&own, &other] {
        std::fs::create_dir_all(d.join("찍음")).unwrap();
        std::fs::write(d.join("찍음").join("a.png"), "x").unwrap();
        std::fs::write(d.join(".env"), "x").unwrap();
    }
    let read = |p: PathBuf| {
        e.ask("Read", json!({ "file_path": p.to_str().unwrap() }))
            .0
            .is_none()
    };
    assert!(read(own.join("찍음").join("a.png")));
    assert!(!read(own.join(".env")));
    assert!(!read(other.join("찍음").join("a.png")));
    assert!(!read(
        own.join("..")
            .join("999-다른-카드")
            .join("찍음")
            .join("a.png")
    ));
    assert!(!read(data.join("dendra.db")));
}

#[test]
fn 카드_212_이어_붙인_시험_줄도_앞으로_묻지_않는다() {
    let e = env("이어 붙인 시험");
    let go = |command: &str, keep: bool| {
        e.state.answers.lock().unwrap().clear();
        let control: Arc<dyn Control> = Arc::new(Ctl(Arc::clone(&e.state)));
        let asked = Mutex::new(None);
        e.s.ask_person(
            e.node,
            &control,
            PermissionAsk {
                request_id: "req-1".into(),
                tool: "PowerShell".into(),
                input: json!({ "command": command }),
                tool_use_id: None,
                description: None,
            },
            true,
            (&e.work, Some("가게"), &[]),
            &|p| {
                if let Progress::Permission(a) = p {
                    e.s.answer_permission(e.node, &a.id, true, keep).unwrap();
                    *asked.lock().unwrap() = Some(a.always_what.clone());
                }
            },
        );
        asked.into_inner().unwrap()
    };
    let test = Some(Some("npm test".to_string()));
    assert_eq!(
        go(
            "npm test | Select-Object -Last 15; git status --short",
            true
        ),
        test
    );
    for quiet in [
        "npm test",
        "npm test 2>&1 | Out-String; \"exit=$LASTEXITCODE\"",
        "git log --oneline -3; npm test",
    ] {
        assert_eq!(go(quiet, false), None, "{quiet}");
    }
    for asks in [
        "npm test -u; git status --short",
        "npm test; Set-Content a b",
        r"npm test; Get-Content C:\Windows\win.ini",
    ] {
        assert!(go(asks, false).is_some(), "{asks}");
    }
}

#[test]
fn 카드_210_이_답에서는_그만_묻기() {
    use crate::always::Keep;
    let e = env("그만 묻기");
    let go = |command: &str, service: Option<&str>, allow: bool, keep: Keep| {
        e.state.answers.lock().unwrap().clear();
        let control: Arc<dyn Control> = Arc::new(Ctl(Arc::clone(&e.state)));
        let asked = Mutex::new(None);
        e.s.ask_person(
            e.node,
            &control,
            PermissionAsk {
                request_id: "req-1".into(),
                tool: "PowerShell".into(),
                input: json!({ "command": command }),
                tool_use_id: None,
                description: None,
            },
            true,
            (&e.work, service, &[]),
            &|p| {
                if let Progress::Permission(a) = p {
                    e.s.answer_permission(e.node, &a.id, allow, keep).unwrap();
                    *asked.lock().unwrap() = Some(a.rest);
                }
            },
        );
        let answer = e.state.answers.lock().unwrap()[0].clone();
        (
            asked.into_inner().unwrap(),
            matches!(answer, PermissionAnswer::Allow { .. }),
        )
    };
    let shop = Some("가게");
    e.s.test_running(e.node, true);
    assert_eq!(
        go("node a.js; node b.js", shop, true, Keep::Rest),
        (Some(false), true)
    );
    assert_eq!(
        go("node b.js; node c.js", shop, true, Keep::Once),
        (Some(false), true)
    );
    assert_eq!(
        go("Remove-Item a", shop, true, Keep::Rest),
        (Some(false), true)
    );
    assert_eq!(
        go("node c.js; node d.js", None, true, Keep::Rest),
        (Some(false), true)
    );
    assert_eq!(
        go("node c.js; node d.js", shop, true, Keep::Rest),
        (Some(true), true)
    );
    assert_eq!(
        go("node d.js; node e.js", shop, false, Keep::Once),
        (None, true)
    );
    for command in [
        "Remove-Item a".to_string(),
        "git push".to_string(),
        format!("node a.js {}", "가 ".repeat(9000)),
    ] {
        let (asked, _) = go(&command, shop, true, Keep::Once);
        assert!(asked.is_some(), "{}", command.len());
    }
    e.s.test_left(e.node);
    assert_eq!(
        go("node f.js; node g.js", shop, true, Keep::Once),
        (None, true)
    );
    assert_eq!(go("git push", shop, true, Keep::Once), (None, false));
    e.s.test_running(e.node, false);
    e.s.test_running(e.node, true);
    for allow in [true, true, false, true] {
        let (asked, _) = go("node f.js; node g.js", shop, allow, Keep::Once);
        assert!(asked.is_some());
    }
    assert_eq!(
        go("node f.js; node g.js", shop, true, Keep::Rest),
        (Some(false), true)
    );
    e.s.test_running(e.node, false);
    assert!(
        e.log()
            .iter()
            .any(|l| l.to_string().contains("이 답에서는 그만 묻기로 한 명령")),
        "{:?}",
        e.log()
    );
}

#[test]
fn 지식_저장소_전체_검색은_묻지_않는다() {
    let e = env("전체 검색");
    assert!(e.knowledge.join("roles").join("secretary").is_dir());
    let (asked, _) = e.ask(
        "Grep",
        json!({ "pattern": "계획", "path": e.knowledge.to_str().unwrap() }),
    );
    assert!(asked.is_none(), "{asked:?}");
}

#[test]
fn 이을_표와_이어_읽을_파일도_같은_자리_확인을_거친다() {
    let e = env("두 표");
    let csv = "지점,금액\n강남,1\n홍대,2\n";
    std::fs::write(e.work.join("주문 표.csv"), csv).unwrap();
    std::fs::write(e.knowledge.join("지점.csv"), "지점,구\n강남,강남구\n").unwrap();
    let outside = e.data.parent().unwrap().parent().unwrap().join("밖.csv");
    std::fs::write(&outside, csv).unwrap();
    std::fs::write(e.work.join("db_password.csv"), csv).unwrap();
    let go = |spec: dendra_core::table::Spec| {
        crate::table::handle(&e.s, "주문 표.csv", &spec, None, Some(e.node))
    };
    let join = |file: String| dendra_core::table::Spec {
        join: Some(file),
        on: vec!["지점".into()],
        sum: vec!["1.금액".into()],
        ..Default::default()
    };
    match go(join(e.knowledge.join("지점.csv").display().to_string())) {
        Response::Table { text } => {
            assert!(text.starts_with("주문 표.csv + 지점.csv · "), "{text}");
            assert!(text.contains("합(금액)\n1\n"), "{text}");
        }
        other => panic!("{other:?}"),
    }
    for bad in [outside.display().to_string(), "db_password.csv".into()] {
        for spec in [
            join(bad.clone()),
            dendra_core::table::Spec {
                more: vec![bad.clone()],
                count: true,
                ..Default::default()
            },
        ] {
            match go(spec) {
                Response::Error { message } => {
                    assert!(
                        message.contains("읽을 수 있는 파일이 아닙니다"),
                        "{message}"
                    )
                }
                other => panic!("{bad}: {other:?}"),
            }
        }
    }
}

fn asks(e: &Env, tool: &str, input: Value, cwd: &Path, service: Option<&str>) -> bool {
    e.state.answers.lock().unwrap().clear();
    let control: Arc<dyn Control> = Arc::new(Ctl(Arc::clone(&e.state)));
    let asked = Mutex::new(false);
    e.s.ask_person(
        e.node,
        &control,
        PermissionAsk {
            request_id: "req-1".into(),
            tool: tool.into(),
            input: input.clone(),
            tool_use_id: None,
            description: None,
        },
        true,
        (cwd, service, &[]),
        &|p| {
            if let Progress::Permission(a) = p {
                e.s.answer_permission(e.node, &a.id, false, false).unwrap();
                *asked.lock().unwrap() = true;
            }
        },
    );
    let asked = asked.into_inner().unwrap();
    let answer = e.state.answers.lock().unwrap()[0].clone();
    assert_eq!(answer == PermissionAnswer::Allow { input }, !asked);
    asked
}

#[test]
fn 보기만_하는_명령_줄은_묻지_않고_나머지는_묻는다() {
    let e = env("보기만");
    let sh = |c: &str, s: Option<&str>| asks(&e, "PowerShell", json!({"command": c}), &e.work, s);
    let shop = Some("가게");
    let look = r#"git status --short; "---"; git log --oneline -3 | Select-Object -First 2"#;
    assert!(!sh(look, shop));
    assert!(
        e.log()
            .last()
            .unwrap()
            .to_string()
            .contains("보기만 하는 명령")
    );
    assert!(sh(look, None));
    assert!(sh("git status; git commit -m x", shop));

    let origin = e.service.join("src").join("main.txt");
    let outside = e.data.parent().unwrap().parent().unwrap().join("밖.txt");
    std::fs::write(&outside, "밖").unwrap();
    assert!(!sh("git diff", shop));
    assert!(!sh(r"Get-Content src\main.txt; ls src", shop));
    assert!(!sh(&format!("Get-Content \"{}\"", origin.display()), shop));
    for no in [
        format!("Get-Content \"{}\"", outside.display()),
        format!("Get-Content \"{}\"", e.data.join("dendra.db").display()),
        format!("ls \"{}\"", e.data.display()),
        r"Get-Content src\main.txt, x".into(),
        r"Get-Content ..\..\..\dendra.db".into(),
        r"Get-Content \\localhost\C$\x.txt".into(),
        "Get-Content src/없음.txt".into(),
    ] {
        assert!(sh(&no, shop), "{no}");
    }
    let fake = e.work.join("src").join("가짜");
    std::fs::create_dir_all(&fake).unwrap();
    std::fs::write(fake.join("HEAD"), "ref: refs/heads/main").unwrap();
    assert!(sh("git status", shop));
    assert!(!sh("ls src", shop));
    std::fs::remove_dir_all(&fake).unwrap();
    assert!(!sh("git status", shop));
    std::fs::write(e.work.join(".env"), "A=1").unwrap();
    assert!(sh("Get-Content .env", shop));
    assert!(sh("git diff", shop));
    assert!(!sh("git diff --stat", shop));
}

#[cfg(windows)]
#[test]
fn 바로가기로_부른_작업_폴더도_안으로_본다() {
    let e = env("바로가기");
    let top = e.data.parent().unwrap().parent().unwrap();
    let link = |at: &Path, to: &Path| {
        let ok = Command::new("cmd")
            .args(["/d", "/c", "mklink", "/J"])
            .args([at, to])
            .output()
            .unwrap();
        assert!(ok.status.success(), "{ok:?}");
    };
    let door = top.join("바로가기");
    link(&door, e.data.parent().unwrap());
    let rest = e.work.strip_prefix(e.data.parent().unwrap()).unwrap();
    let cwd = door.join(rest);
    let file = |p: PathBuf| json!({"file_path": p.to_str().unwrap()});
    let shop = Some("가게");
    assert!(!asks(
        &e,
        "Read",
        file(cwd.join("src/main.txt")),
        &cwd,
        shop
    ));
    assert!(!asks(
        &e,
        "Read",
        file(e.work.join("src/main.txt")),
        &cwd,
        shop
    ));
    let look = json!({"command": format!("Get-Content \"{}\"", cwd.join("src").join("main.txt").display())});
    assert!(!asks(&e, "PowerShell", look, &cwd, shop));
    let gate = top.join("원본 바로가기");
    link(&gate, &e.service);
    e.s.store()
        .set_service("가게", gate.to_str().unwrap())
        .unwrap();
    assert!(!asks(
        &e,
        "Read",
        file(gate.join("src/main.txt")),
        &cwd,
        shop
    ));
    let find = json!({"pattern": "안녕", "path": gate.to_str().unwrap()});
    assert!(!asks(&e, "Grep", find.clone(), &cwd, shop));
    std::fs::write(e.service.join(".env"), "A=1").unwrap();
    assert!(asks(&e, "Read", file(gate.join(".env")), &cwd, shop));
    assert!(asks(&e, "Grep", find, &cwd, shop));
    std::fs::remove_dir(&gate).unwrap();
    for p in [cwd.join("값.md"), e.work.join("값.md")] {
        let a = crate::words::asked("r", None, "Write", &file(p), &cwd, 60);
        assert_eq!(a.target.as_deref(), Some("값.md"));
    }
    let out = top.join("다른 곳");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("a.txt"), "밖").unwrap();
    link(&e.work.join("샛길"), &out);
    assert!(asks(&e, "Read", file(cwd.join("샛길/a.txt")), &cwd, shop));
    let look = json!({"command": r"Get-Content 샛길\a.txt"});
    assert!(asks(&e, "PowerShell", look, &cwd, shop));
    let a = crate::words::asked("r", None, "Write", &file(out.join("a.txt")), &cwd, 60);
    assert!(a.target.unwrap().contains("작업 폴더 밖"));
    std::fs::remove_dir(e.work.join("샛길")).unwrap();
    std::fs::remove_dir(&door).unwrap();
}

#[test]
fn 회사_폴더_맨_위의_새_파일은_자리를_알리고_거절한다() {
    use crate::allow::{Auto, top_write};
    use dendra_core::lang::Lang;
    let e = env("맨 위");
    std::fs::write(e.knowledge.join("메일 서명.md"), "옛것\n").unwrap();
    let at = |tool: &str, path: &str, cwd: &Path| {
        let key = if tool == "NotebookEdit" {
            "notebook_path"
        } else {
            "file_path"
        };
        top_write(&e.s, tool, &json!({ key: path }), cwd, Lang::Ko)
    };
    let top = |name: &str| e.knowledge.join(name).to_str().unwrap().to_string();
    for (tool, path) in [
        ("Write", top("채용 글.md")),
        ("Write", "안내문.html".to_string()),
        (
            "Edit",
            format!("{}/./새 글.txt", top("").replace('\\', "/")),
        ),
        ("NotebookEdit", top("셈.ipynb")),
    ] {
        let Auto::Refuse(why) = at(tool, &path, &e.knowledge) else {
            panic!("{tool} {path}")
        };
        let name = path.rsplit(['/', '\\']).next().unwrap();
        assert!(why.contains(&format!("`drafts/{name}`")), "{why}");
        assert!(!e.knowledge.join(name).exists());
    }
    for path in [top("메일 서명.md"), top("README.md")] {
        assert_eq!(at("Edit", &path, &e.knowledge), Auto::Allow, "{path}");
    }
    for (tool, path) in [
        ("Write", top(&native(r"drafts\채용 글.md"))),
        ("Write", top(".env")),
        ("Write", top(&native(r"..\밖.md"))),
        ("Write", r"\\192.0.2.1\공유\글.md".to_string()),
        ("Read", top("채용 글.md")),
        ("Bash", top("채용 글.md")),
    ] {
        assert_eq!(at(tool, &path, &e.knowledge), Auto::Ask, "{tool} {path}");
    }
    let new = e.work.join("새 파일.md");
    assert_eq!(at("Write", new.to_str().unwrap(), &e.work), Auto::Ask);
    let session = e.knowledge.join("company").join("session");
    std::fs::create_dir_all(&session).unwrap();
    std::fs::write(
        session.join("claude-settings.json"),
        r#"{"permissions": {"ask": ["Edit"]}}"#,
    )
    .unwrap();
    git(&e.knowledge, &["add", "company/session"]);
    git(&e.knowledge, &["commit", "-q", "-m", "쓰기는 묻는다"]);
    assert_eq!(at("Edit", &top("README.md"), &e.knowledge), Auto::Ask);
    assert!(matches!(
        at("Write", &top("채용 글.md"), &e.knowledge),
        Auto::Refuse(_)
    ));
}

#[test]
fn 맨_위_거절은_사람에게_묻지_않는다() {
    let e = env("맨 위 턴");
    let ask = |name: &str| {
        e.state.answers.lock().unwrap().clear();
        let control: Arc<dyn Control> = Arc::new(Ctl(Arc::clone(&e.state)));
        let asked = Mutex::new(false);
        let path = e.knowledge.join(name);
        e.s.ask_person(
            e.node,
            &control,
            PermissionAsk {
                request_id: "req-1".into(),
                tool: "Write".into(),
                input: json!({"file_path": path.to_str().unwrap(), "content": "글"}),
                tool_use_id: None,
                description: None,
            },
            true,
            (&e.knowledge, None, &[]),
            &|_| *asked.lock().unwrap() = true,
        );
        assert!(!asked.into_inner().unwrap(), "{name}");
        e.state.answers.lock().unwrap()[0].clone()
    };
    let PermissionAnswer::Deny { message } = ask("채용 글.md") else {
        panic!()
    };
    assert!(message.contains("`drafts/채용 글.md`"), "{message}");
    assert!(matches!(ask("README.md"), PermissionAnswer::Allow { .. }));
    let log = e.log();
    assert_eq!(log.len(), 2);
    assert_eq!(log[0]["by"], "Dendra");
    assert_eq!(log[0]["answer"], "거절");
}
