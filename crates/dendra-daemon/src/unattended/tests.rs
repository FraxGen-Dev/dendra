use super::*;

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dendra_core::adapter::claude::auth_plan;
use dendra_core::adapter::{
    Adapter, AuthUse, Control, Event, EventStream, OpenRequest, Opened, TurnEnd, TurnOptions, Usage,
};
use dendra_core::board::State;
use dendra_core::proto::{Request, Response};
use dendra_core::store::{LedgerEntry, Store};

use crate::transcript::Backup;

// ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct Seen {
    opens: AtomicUsize,
    options: Mutex<Vec<TurnOptions>>,
    auths: Mutex<Vec<AuthUse>>,
    sent: Mutex<Vec<String>>,
    keys: Mutex<Vec<&'static str>>,
    cost: Mutex<Option<f64>>,
    profiles: Mutex<Vec<dendra_core::adapter::SessionProfile>>,
}

struct Agent(Arc<Seen>);
struct Ctl(Arc<Seen>);
struct Script {
    session_id: String,
    step: u8,
    cost: f64,
}

impl Adapter for Agent {
    fn provider(&self) -> &'static str {
        "claude"
    }
    fn fixes_session_id(&self) -> bool {
        true
    }
    fn open(&self, req: &OpenRequest<'_>) -> Result<Opened, String> {
        self.0.opens.fetch_add(1, Ordering::SeqCst);
        self.0.options.lock().unwrap().push(req.options.clone());
        self.0.auths.lock().unwrap().push(req.auth.clone());
        self.0.profiles.lock().unwrap().push(req.profile.clone());
        Ok(Opened {
            control: Arc::new(Ctl(Arc::clone(&self.0))),
            events: Box::new(Script {
                session_id: req.open.session_id().to_string(),
                step: 0,
                cost: self.0.cost.lock().unwrap().unwrap_or(0.001),
            }),
        })
    }
    fn auth(&self, want: AuthWant, _present: &dyn Fn(&str) -> bool) -> Result<AuthUse, String> {
        let keys = self.0.keys.lock().unwrap().clone();
        auth_plan(want, &|n| keys.contains(&n))
    }
}

impl Control for Ctl {
    fn pid(&self) -> u32 {
        1
    }
    fn send(&self, text: &str) -> io::Result<()> {
        self.0.sent.lock().unwrap().push(text.to_string());
        Ok(())
    }
    fn interrupt(&self) -> io::Result<()> {
        Ok(())
    }
    fn close_input(&self) {}
    fn wait_exit(&self, _timeout: Duration) -> bool {
        true
    }
    fn kill_tree(&self) -> io::Result<()> {
        Ok(())
    }
    fn stderr_tail(&self) -> String {
        String::new()
    }
}

impl EventStream for Script {
    fn next_event(&mut self) -> io::Result<Option<Event>> {
        self.step += 1;
        Ok(match self.step {
            1 => Some(Event::Init {
                session_id: self.session_id.clone(),
            }),
            2 => Some(Event::Assistant {
                uuid: dendra_core::adapter::new_session_id(),
                text: "끝".into(),
                edits: Vec::new(),
                parts: Vec::new(),
                model: None,
            }),
            3 => Some(Event::TurnEnd(TurnEnd {
                outcome: "completed".into(),
                subtype: "success".into(),
                is_error: false,
                text: "끝".into(),
                cost_usd: Some(self.cost),
                duration_ms: Some(10),
                usage: Some(Usage::default()),
                denied: Vec::new(),
            })),
            _ => None,
        })
    }
}

// ---------------------------------------------------------------------------------------------

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        crate::scratch::clean(&self.0);
    }
}

fn git(dir: &Path, args: &[&str]) {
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

struct Env {
    repo: PathBuf,
    s: Arc<Sessions>,
    seen: Arc<Seen>,
    _t: Temp,
}

impl Drop for Env {
    fn drop(&mut self) {
        self.s.set_queue(std::sync::mpsc::channel().0);
        let until = Instant::now() + Duration::from_secs(10);
        while Arc::strong_count(&self.s) > 1 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

fn env(name: &str, handoff_rules: Option<&str>) -> Env {
    env_opts(name, handoff_rules, false)
}

fn env_opts(name: &str, handoff_rules: Option<&str>, with_data: bool) -> Env {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let top = std::env::temp_dir().join(format!(
        "dendra 시험 무인 {name} {}-{n}",
        std::process::id()
    ));
    let repo = top.join(dendra_core::paths::native(r"회사 자료\지식 저장소"));
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("template")
            .join("ko"),
        &repo,
    );
    if let Some(r) = handoff_rules {
        std::fs::write(repo.join("board").join("handoff.md"), r).unwrap();
    }
    crate::scratch::git_repo(
        &repo,
        None,
        &[
            ("user.name", "시험 사용자"),
            ("user.email", "test@example.invalid"),
        ],
        &[],
        "뼈대",
    );
    let data = top.join(dendra_core::paths::native(r"데이터 폴더\노드 저장소"));
    std::fs::create_dir_all(&data).unwrap();
    let seen = Arc::new(Seen::default());
    let mut sessions = Sessions::new(
        Store::open(&data.join("dendra.db")).unwrap(),
        Box::new(Agent(Arc::clone(&seen))),
        Backup::new(data.join("transcripts")),
    )
    .with_worktrees(data.join("worktrees"));
    if with_data {
        sessions = sessions.with_data(data.clone());
    }
    let s = Arc::new(sessions);
    start(Arc::clone(&s), Duration::from_millis(100));
    let r = crate::cards::handle(
        &Request::KnowledgeConnect {
            path: repo.to_str().unwrap().into(),
            hr_plan: None,
            anyway: false,
        },
        &s,
    );
    assert!(matches!(r, Response::Knowledge { .. }), "{r:?}");
    Env {
        repo,
        s,
        seen,
        _t: Temp(top),
    }
}

fn ask(e: &Env, req: Request) -> Response {
    crate::answer(&req, &e.s)
}

fn ok(e: &Env, req: Request) -> Response {
    let r = ask(e, req.clone());
    assert!(!matches!(r, Response::Error { .. }), "{req:?}: {r:?}");
    r
}

fn err(e: &Env, req: Request) -> String {
    match ask(e, req.clone()) {
        Response::Error { message } => message,
        other => panic!("{req:?}가 성공하면 안 된다: {other:?}"),
    }
}

fn new_card(e: &Env, title: &str, role: &str) -> u32 {
    let Response::CardChange { change } = ok(
        e,
        Request::CardNew {
            title: title.into(),
            service: None,
            feature: None,
            role: Some(role.into()),
            conditions: vec![format!("{title}이(가) 끝났다")],
            body: None,
            requester: Some("대표".into()),
        },
    ) else {
        panic!()
    };
    change.cards[0].number
}

fn mv(number: u32, to: &str, by: &str) -> Request {
    Request::CardMove {
        number,
        to: to.into(),
        by: Some(by.into()),
        reason: None,
        waiting: None,
    }
}

fn finish(e: &Env, number: u32, worker: &str, reviewer: &str) -> Vec<String> {
    let card = match ok(e, Request::CardShow { number }) {
        Response::Card { card } => card,
        other => panic!("{other:?}"),
    };
    if card.state == Some(State::Waiting) {
        ok(e, mv(number, "진행", worker));
    }
    ok(
        e,
        Request::CardCheck {
            number,
            index: 1,
            undo: false,
            seen: None,
            by: None,
        },
    );
    ok(e, mv(number, "검토", worker));
    match ok(e, mv(number, "완료", reviewer)) {
        Response::CardChange { change } => change.notices,
        other => panic!("{other:?}"),
    }
}

fn wait_ready(e: &Env, n: usize) -> Vec<ReadyRun> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let Response::Schedules { ready, .. } = ok(e, Request::ScheduleList) else {
            panic!()
        };
        if ready.len() >= n {
            return ready;
        }
        assert!(
            Instant::now() < deadline,
            "시작 기다림 {n}개를 기다리다 시간이 지났다: {ready:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn wait_outcome(e: &Env, id: i64) -> Schedule {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let s = e.s.store().schedule(id).unwrap().unwrap();
        if s.last_outcome.is_some() {
            return s;
        }
        assert!(Instant::now() < deadline, "예약 {id}의 결과를 기다렸다");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn wait_ledger(e: &Env, cause: &str, n: usize) -> Vec<LedgerEntry> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let rows: Vec<LedgerEntry> = {
            let st = e.s.store();
            let (list, _) = st.ledger_list(None, None).unwrap();
            list.iter()
                .filter(|r| r.cause == cause)
                .map(|r| st.ledger_entry(r.id).unwrap().unwrap())
                .collect()
        };
        if rows.len() >= n {
            return rows;
        }
        assert!(
            Instant::now() < deadline,
            "{cause} 줄 {n}개를 기다리다 시간이 지났다: {rows:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn schedule(card: u32, at: &str) -> Request {
    Request::ScheduleAdd {
        node_id: None,
        card: Some(card),
        at: at.into(),
        every: None,
        message: "어제 일을 정리한다".into(),
        permission: None,
        auth: None,
        model: Some("haiku".into()),
        budget_usd: Some("0.05".into()),
        max_runs: None,
        expires: None,
    }
}

// ---------------------------------------------------------------------------------------------

#[test]
fn 반복_간격() {
    assert_eq!(every_minutes("30m"), Ok(30));
    assert_eq!(every_minutes("2h"), Ok(120));
    assert_eq!(every_minutes("1d"), Ok(1440));
    assert_eq!(every_minutes("1w"), Ok(10080));
    assert!(every_minutes("5m").unwrap_err().contains("10분"));
    assert!(every_minutes("1y").is_err());
    assert!(every_minutes("").is_err());
    assert!(every_minutes("한시간").is_err());
}

#[test]
fn 구독_로그인_예약은_준비만_하고_한_번_누르면_사람이_시작한_것으로_남는다() {
    let e = env("예약 준비", None);
    e.seen.keys.lock().unwrap().push("ANTHROPIC_API_KEY");
    let card = new_card(&e, "매일 정리", "비서");
    let Response::Schedules {
        schedules, notices, ..
    } = ok(&e, schedule(card, "+1s"))
    else {
        panic!()
    };
    let s = &schedules[0];
    assert_eq!(s.card, Some(card));
    assert_eq!(s.permission_mode, "dontAsk");
    assert_eq!(s.auth, "login");
    assert!(notices[0].contains("시작 기다림"), "{notices:?}");

    let ready = wait_ready(&e, 1);
    let r = &ready[0];
    assert_eq!(r.state, "waiting");
    assert_eq!(r.source, "schedule");
    assert_eq!(r.source_ref, format!("예약 {}", s.id));
    assert_eq!(r.schedule_id, Some(s.id));
    assert_eq!(r.node_id, s.node_id);
    assert_eq!(r.message, "어제 일을 정리한다");
    assert_eq!(r.options.permission_mode.as_deref(), Some("dontAsk"));
    assert_eq!(r.options.model.as_deref(), Some("haiku"));
    let done = wait_outcome(&e, s.id);
    assert_eq!(done.next_at, None, "한 번짜리는 끝났다");
    assert_eq!(
        done.last_outcome.as_deref(),
        Some(format!("시작 기다림(준비 {})", r.id).as_str())
    );
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(
        e.seen.opens.load(Ordering::SeqCst),
        0,
        "스스로 시작하지 않았다"
    );
    assert!(e.s.store().ledger_list(None, None).unwrap().0.is_empty());
    let Response::Card { card: c } = ok(&e, Request::CardShow { number: card }) else {
        panic!()
    };
    assert!(
        c.log
            .iter()
            .any(|l| l.contains(&format!("시작 기다림(준비 {})", r.id))),
        "{:?}",
        c.log
    );

    let Response::Started { node_id, notices } = ok(
        &e,
        Request::ReadyStart {
            id: r.id,
            by: Some("김 대리".into()),
        },
    ) else {
        panic!()
    };
    assert_eq!(node_id, s.node_id);
    assert!(notices[0].contains("김 대리"), "{notices:?}");
    let rows = wait_ledger(&e, "person", 1);
    let row = &rows[0];
    assert_eq!(row.outcome, "completed");
    assert_eq!(row.requester, "김 대리");
    assert_eq!(
        row.run.cause_ref.as_deref(),
        Some(format!("예약 {}에서 준비됨", s.id).as_str())
    );
    assert_eq!(row.run.auth.as_deref(), Some("login"));
    assert_eq!(row.run.auth_env, None);
    assert_eq!(row.request, "어제 일을 정리한다");
    let o = e.seen.options.lock().unwrap()[0].clone();
    assert_eq!(o.permission_mode.as_deref(), Some("dontAsk"));
    assert!(o.no_prompts);
    assert_eq!(o.max_budget_cents, Some(5));
    assert_eq!(o.model.as_deref(), Some("haiku"));
    let a = e.seen.auths.lock().unwrap()[0].clone();
    assert!(a.remove.contains(&"ANTHROPIC_API_KEY".to_string()), "{a:?}");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let r = e.s.store().ready(r.id).unwrap().unwrap();
        if r.ledger_id.is_some() {
            assert_eq!(r.ledger_id, Some(row.id));
            assert_eq!(r.state, "started");
            assert_eq!(r.decided_by.as_deref(), Some("김 대리"));
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(50));
    }
    let s2 = e.s.store().schedule(s.id).unwrap().unwrap();
    assert_eq!(s2.last_ledger_id, Some(row.id));
    assert!(err(&e, Request::ReadyStart { id: r.id, by: None }).contains("이미 정해졌습니다"));
    assert!(err(&e, Request::ReadyStart { id: 999, by: None }).contains("없습니다"));
    let Response::Schedules { ready, .. } = ok(&e, Request::ScheduleList) else {
        panic!()
    };
    assert!(ready.is_empty(), "기다리는 것만 보인다");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(e.seen.opens.load(Ordering::SeqCst), 1);
    assert!(
        e.s.store()
            .ledger_list(None, None)
            .unwrap()
            .0
            .iter()
            .all(|r| r.cause == "person")
    );

    ok(&e, schedule(card, "+1s"));
    let ready = wait_ready(&e, 1);
    ok(
        &e,
        Request::ReadySkip {
            id: ready[0].id,
            by: None,
        },
    );
    assert!(
        err(
            &e,
            Request::ReadyStart {
                id: ready[0].id,
                by: None
            }
        )
        .contains("skipped")
    );
    assert_eq!(e.seen.opens.load(Ordering::SeqCst), 1);
    ok(&e, Request::ScheduleRemove { id: s.id });
    assert!(err(&e, Request::ScheduleRemove { id: s.id }).contains("없습니다"));
}

#[test]
fn api_키와_클라우드_사업자_예약은_사람_없이_돈다() {
    let e = env("예약 키", None);
    e.seen.keys.lock().unwrap().push("ANTHROPIC_API_KEY");
    let card = new_card(&e, "매일 정리", "비서");
    let mut r = schedule(card, "+1s");
    if let Request::ScheduleAdd { auth, .. } = &mut r {
        *auth = Some("api_key".into());
    }
    let Response::Schedules {
        schedules, notices, ..
    } = ok(&e, r)
    else {
        panic!()
    };
    let s = &schedules[0];
    assert!(notices[0].contains("API 키로 돕니다"), "{notices:?}");
    let rows = wait_ledger(&e, "schedule", 1);
    let row = &rows[0];
    assert_eq!(row.outcome, "completed");
    assert_eq!(
        row.run.cause_ref.as_deref(),
        Some(format!("예약 {}", s.id).as_str())
    );
    assert_eq!(row.run.auth.as_deref(), Some("api_key"));
    assert_eq!(row.run.auth_env.as_deref(), Some("ANTHROPIC_API_KEY"));
    let done = wait_outcome(&e, s.id);
    assert_eq!(done.last_outcome.as_deref(), Some("completed"));
    assert_eq!(done.last_ledger_id, Some(row.id));
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(e.seen.opens.load(Ordering::SeqCst), 1);
    assert!(e.s.store().ready_list(false).unwrap().is_empty());

    *e.seen.keys.lock().unwrap() = vec!["CLAUDE_CODE_USE_BEDROCK"];
    let Response::Schedules {
        schedules, notices, ..
    } = ok(&e, schedule(card, "+1s"))
    else {
        panic!()
    };
    assert!(notices[0].contains("클라우드 사업자"), "{notices:?}");
    let rows = wait_ledger(&e, "schedule", 2);
    let row = rows
        .iter()
        .find(|r| r.run.cause_ref.as_deref() == Some(&format!("예약 {}", schedules[0].id)))
        .unwrap();
    assert_eq!(row.run.auth.as_deref(), Some("cloud"));
    assert_eq!(row.run.auth_env.as_deref(), Some("CLAUDE_CODE_USE_BEDROCK"));
    assert!(e.s.store().ready_list(false).unwrap().is_empty());
}

#[test]
fn 예약은_넓은_권한과_짧은_반복과_지난_시각과_없는_api_키를_받지_않는다() {
    let e = env("예약 거절", None);
    let card = new_card(&e, "주간 보고", "비서");
    for mode in ["bypassPermissions", "auto"] {
        let mut r = schedule(card, "+1h");
        if let Request::ScheduleAdd { permission, .. } = &mut r {
            *permission = Some(mode.into());
        }
        assert!(err(&e, r).contains("사람 없이 쓰지 않습니다"), "{mode}");
    }
    let mut r = schedule(card, "+1h");
    if let Request::ScheduleAdd { every, .. } = &mut r {
        *every = Some("5m".into());
    }
    assert!(err(&e, r).contains("10분"));
    assert!(err(&e, schedule(card, "2000-01-01 00:00")).contains("지난 시각"));
    let mut r = schedule(card, "+1h");
    if let Request::ScheduleAdd { auth, .. } = &mut r {
        *auth = Some("api_key".into());
    }
    assert!(err(&e, r.clone()).contains("ANTHROPIC_API_KEY"));
    e.seen.keys.lock().unwrap().push("ANTHROPIC_API_KEY");
    let Response::Schedules { schedules, .. } = ok(&e, r) else {
        panic!()
    };
    assert_eq!(schedules[0].auth, "api_key");
    let n =
        e.s.store()
            .add_node(&dendra_core::store::NewNode {
                parent_id: None,
                kind: "request".into(),
                title: "세션 없음".into(),
            })
            .unwrap();
    let mut r = schedule(card, "+1h");
    if let Request::ScheduleAdd { node_id, card, .. } = &mut r {
        *node_id = Some(n.id);
        *card = None;
    }
    assert!(err(&e, r).contains("세션이 없습니다"));
}

#[test]
fn api_키가_없으면_남의_트리거를_거절하고_있으면_api_키로만_돈다() {
    let e = env("트리거", None);
    let card = new_card(&e, "문의 확인", "비서");
    let trig = Request::Trigger {
        from: "웹훅 고객문의".into(),
        node_id: None,
        card: Some(card),
        message: "새 문의를 확인한다".into(),
    };
    let m = err(&e, trig.clone());
    assert!(m.contains("API 키가 설정된 경우에만"), "{m}");
    assert!(m.contains("웹훅 고객문의"), "{m}");
    e.seen.keys.lock().unwrap().push("CLAUDE_CODE_OAUTH_TOKEN");
    err(&e, trig.clone());
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(e.seen.opens.load(Ordering::SeqCst), 0);

    e.seen.keys.lock().unwrap().push("ANTHROPIC_API_KEY");
    let Response::Started { notices, .. } = ok(&e, trig) else {
        panic!()
    };
    assert!(notices[0].contains("API 키"));
    let rows = wait_ledger(&e, "trigger", 1);
    assert_eq!(rows[0].run.auth.as_deref(), Some("api_key"));
    assert_eq!(rows[0].run.auth_env.as_deref(), Some("ANTHROPIC_API_KEY"));
    assert_eq!(rows[0].run.cause_ref.as_deref(), Some("웹훅 고객문의"));
    assert_eq!(rows[0].requester, "웹훅 고객문의");
    let o = e.seen.options.lock().unwrap()[0].clone();
    assert_eq!(o.permission_mode.as_deref(), Some("dontAsk"));
    assert!(o.no_prompts);
    assert_eq!(
        o.max_budget_cents,
        Some(50),
        "한 번 비용 상한(기본 0.5달러)"
    );
}

#[test]
fn 남의_트리거는_하루_횟수와_비용_상한에서_멈춘다() {
    let e = env("트리거 상한", None);
    e.seen.keys.lock().unwrap().push("ANTHROPIC_API_KEY");
    let p = e.repo.join("company").join("rules").join("unattended.md");
    let t = std::fs::read_to_string(&p)
        .unwrap()
        .replace("- 하루 트리거 횟수: 20", "- 하루 트리거 횟수: 2")
        .replace(
            "- 트리거 한 번 비용(USD): 0.5",
            "- 트리거 한 번 비용(USD): 0.2",
        );
    std::fs::write(&p, t).unwrap();
    let card = new_card(&e, "문의 확인", "비서");
    let other = new_card(&e, "다른 문의", "비서");
    let trig_to = |card: u32| Request::Trigger {
        from: "웹훅".into(),
        node_id: None,
        card: Some(card),
        message: "새 문의".into(),
    };
    let trig = trig_to(card);
    ok(&e, trig.clone());
    ok(&e, trig_to(other));
    let m = err(&e, trig.clone());
    assert!(m.contains("하루 상한 2번"), "{m}");
    wait_ledger(&e, "trigger", 2);
    let m = err(&e, trig.clone());
    assert!(m.contains("하루 상한 2번"), "{m}");
    assert_eq!(e.seen.options.lock().unwrap()[0].max_budget_cents, Some(20));
    let t = std::fs::read_to_string(&p)
        .unwrap()
        .replace("- 하루 트리거 횟수: 2", "- 하루 트리거 횟수: 20")
        .replace(
            "- 하루 트리거 비용(USD): 5",
            "- 하루 트리거 비용(USD): 0.01",
        );
    std::fs::write(&p, t).unwrap();
    let m = err(&e, trig);
    assert!(m.contains("하루 상한 $0.01"), "{m}");
}

#[test]
fn 바쁜_노드로_가는_트리거는_거절하고_세지_않으며_띄우지_못하면_대장에_남는다() {
    use std::sync::atomic::Ordering::SeqCst;
    let e = env("바쁜 노드", None);
    e.seen.keys.lock().unwrap().push("ANTHROPIC_API_KEY");
    let card = new_card(&e, "문의 확인", "비서");
    let node = crate::cards::ensure_card_session(&e.s, card).unwrap().id;
    let trig = Request::Trigger {
        from: "웹훅".into(),
        node_id: None,
        card: Some(card),
        message: "새 문의".into(),
    };
    let first = RunBy {
        cause: "trigger",
        cause_ref: Some("앞 웹훅".into()),
        auth: AuthWant::ApiKey,
        requester: Some("앞 웹훅".into()),
        via: Vec::new(),
        slot: None,
        tree: None,
    };
    let held = e.s.hold(node, &first).unwrap();
    let m = err(&e, trig.clone());
    assert!(m.contains(&crate::session::busy(node)), "{m}");
    assert_eq!(
        e.s.triggers_pending.load(SeqCst),
        0,
        "거절한 것은 세지 않는다"
    );
    let m =
        e.s.send_as(
            node,
            "사람이 보냄",
            &TurnOptions::default(),
            &RunBy::person(),
            &|_| {},
        )
        .unwrap_err();
    assert!(m.contains(&crate::session::busy(node)), "{m}");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(e.seen.opens.load(SeqCst), 0);
    assert!(e.s.store().ledger_list(None, None).unwrap().0.is_empty());

    run_job(
        &e.s,
        Job {
            reserved: None,
            node_id: node,
            message: "늦은 문의".into(),
            options: TurnOptions::default(),
            by: RunBy {
                slot: Some(held.token() + 1000),
                ..first.clone()
            },
            after: After::Nothing,
            slot: None,
        },
    );
    let rows = wait_ledger(&e, "trigger", 1);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].outcome, "not_started");
    assert_eq!(rows[0].run.cause, "trigger");
    assert!(rows[0].result_text.contains("돌리지 못함"), "{:?}", rows[0]);
    drop(held);

    ok(&e, trig);
    let rows = wait_ledger(&e, "trigger", 2);
    assert!(rows.iter().any(|r| r.outcome != "not_started"), "{rows:?}");
    assert_eq!(e.seen.opens.load(SeqCst), 1);
}

#[test]
fn 버려진_일은_잡은_노드_자리를_놓는다() {
    let e = env("버려진 일", None);
    let card = new_card(&e, "자리", "비서");
    let node = crate::cards::ensure_card_session(&e.s, card).unwrap().id;
    let job = |slot: Option<crate::session::Slot>| Job {
        reserved: None,
        node_id: node,
        message: "x".into(),
        options: TurnOptions::default(),
        by: RunBy {
            slot: slot.as_ref().map(crate::session::Slot::token),
            ..RunBy::person()
        },
        after: After::Nothing,
        slot,
    };
    let j = job(Some(e.s.hold(node, &RunBy::person()).unwrap()));
    assert!(e.s.hold(node, &RunBy::person()).is_err(), "잡혀 있다");
    drop(j);
    let q = crate::session::lock(&e.s.queue).take();
    let m =
        e.s.enqueue(job(Some(e.s.hold(node, &RunBy::person()).unwrap())))
            .unwrap_err();
    assert!(m.contains("일꾼"), "{m}");
    let (tx, rx) = std::sync::mpsc::channel::<Job>();
    tx.send(job(Some(e.s.hold(node, &RunBy::person()).unwrap())))
        .unwrap();
    assert!(
        e.s.hold(node, &RunBy::person()).is_err(),
        "큐에 든 일이 잡고 있다"
    );
    drop((tx, rx));
    *crate::session::lock(&e.s.queue) = q;
    drop(e.s.hold(node, &RunBy::person()).unwrap());
}

#[test]
fn 턴_안에서_실패한_트리거는_대장에_한_줄만_남는다() {
    let e = env("한 줄만", None);
    let card = new_card(&e, "문의", "비서");
    let node = crate::cards::ensure_card_session(&e.s, card).unwrap().id;
    let by = RunBy {
        cause: "trigger",
        cause_ref: Some("웹훅".into()),
        auth: AuthWant::ApiKey,
        requester: Some("웹훅".into()),
        via: Vec::new(),
        slot: None,
        tree: None,
    };
    let held = e.s.hold(node, &by).unwrap();
    run_job(
        &e.s,
        Job {
            reserved: None,
            node_id: node,
            message: "새 문의".into(),
            options: TurnOptions::default(),
            by: RunBy {
                slot: Some(held.token()),
                ..by
            },
            after: After::Nothing,
            slot: Some(held),
        },
    );
    let rows = wait_ledger(&e, "trigger", 1);
    std::thread::sleep(Duration::from_millis(200));
    let rows_now = e.s.store().ledger_list(None, None).unwrap().0;
    assert_eq!(rows_now.len(), 1, "{rows_now:?}");
    assert_eq!(rows[0].outcome, "not_started");
    assert!(
        !rows[0].result_text.starts_with("돌리지 못함"),
        "{}",
        rows[0].result_text
    );
    assert!(
        rows[0].result_text.contains("API 키"),
        "{}",
        rows[0].result_text
    );
    assert_eq!(e.s.store().cause_last_day("trigger").unwrap(), (1, 0.0));
    assert_eq!(e.seen.opens.load(Ordering::SeqCst), 0);
    drop(e.s.hold(node, &RunBy::person()).unwrap());
}

const RULES: &str = "---
kind: rule
required: false
---
# 넘기기

## 규칙
- 기획 → 개발: 기획대로 만든 것이 시험을 통과한다
- 개발 → 검증
- 검증 → 배포 담당: 운영 서버에 올린다

## 상한
- 넘기는 횟수: 2
- 비용(USD): 1
- 권한 방식: dontAsk
";

#[test]
fn 앞_카드가_끝나면_다음_역할이_사람_없이_시작되고_상한을_넘으면_멈춘다() {
    let e = env("넘기기", Some(RULES));
    e.seen.keys.lock().unwrap().push("ANTHROPIC_API_KEY");
    let a = new_card(&e, "회원 가입 기획", "기획");
    let notes = finish(&e, a, "김 기획", "이 대표");
    assert!(notes.iter().any(|n| n.contains("넘겼습니다")), "{notes:?}");

    let h = e.s.store().handoff_from(a).unwrap().unwrap();
    assert_eq!((h.root_card, h.depth, h.state.as_str()), (a, 1, "started"));
    let b = h.card;
    let Response::Card { card } = ok(&e, Request::CardShow { number: b }) else {
        panic!()
    };
    assert_eq!(card.role.as_deref(), Some("개발"));
    assert_eq!(card.state, Some(State::Doing));
    assert_eq!(
        card.conditions[0].text,
        "기획대로 만든 것이 시험을 통과한다"
    );
    assert!(card.title.starts_with("개발: "), "{}", card.title);
    let node_b = card.node_id.unwrap();
    assert_eq!(h.node_id, Some(node_b));
    let rows = wait_ledger(&e, "handoff", 1);
    assert_eq!(rows[0].node_id, node_b);
    assert_eq!(rows[0].requester, "보드 규칙");
    assert!(
        rows[0]
            .run
            .cause_ref
            .as_deref()
            .unwrap()
            .contains(&format!("{a:03}"))
    );
    assert_eq!(rows[0].run.auth.as_deref(), Some("api_key"));
    let o = e.seen.options.lock().unwrap()[0].clone();
    assert_eq!(o.permission_mode.as_deref(), Some("dontAsk"));
    assert!(o.no_prompts);
    assert_eq!(o.max_budget_cents, Some(100), "남은 비용");
    let sent = e.seen.sent.lock().unwrap()[0].clone();
    assert!(sent.contains("Dendra가 거절한다"), "{sent}");
    assert!(sent.contains(&card.file), "{sent}");
    assert!(sent.contains("===== 맡은 카드"), "{sent}");
    assert!(
        sent.contains("- [ ] 기획대로 만든 것이 시험을 통과한다"),
        "{sent}"
    );
    assert!(sent.contains("회원 가입 기획이(가) 끝났다"), "{sent}");

    let worker = format!("노드 {node_b}");
    ok(
        &e,
        Request::CardCheck {
            number: b,
            index: 1,
            undo: false,
            seen: None,
            by: None,
        },
    );
    ok(&e, mv(b, "검토", &worker));
    let m = err(&e, mv(b, "완료", &worker));
    assert!(m.contains("작업한 쪽"), "{m}");
    let notes = match ok(&e, mv(b, "완료", "이 대표")) {
        Response::CardChange { change } => change.notices,
        _ => unreachable!(),
    };
    assert!(notes.iter().any(|n| n.contains("넘겼습니다")), "{notes:?}");
    let c = e.s.store().handoff_from(b).unwrap().unwrap();
    assert_eq!((c.root_card, c.depth), (a, 2));
    wait_ledger(&e, "handoff", 2);

    let notes = finish(
        &e,
        c.card,
        &format!("노드 {}", c.node_id.unwrap()),
        "이 대표",
    );
    assert!(
        notes.iter().any(|n| n.contains("넘기기를 멈췄습니다")),
        "{notes:?}"
    );
    let d = e.s.store().handoff_from(c.card).unwrap().unwrap();
    assert_eq!((d.state.as_str(), d.depth, d.node_id), ("stopped", 3, None));
    assert!(d.note.contains("횟수 상한 2번"), "{}", d.note);
    assert!(d.note.contains("'배포'"), "{}", d.note);
    let Response::Card { card } = ok(&e, Request::CardShow { number: d.card }) else {
        panic!()
    };
    assert_eq!(card.state, Some(State::Blocked));
    assert_eq!(card.node_id, None, "세션을 시작하지 않았다");
    assert!(
        card.log.iter().any(|l| l.contains("기다림: 사람 승인")),
        "{:?}",
        card.log
    );
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(
        e.seen.opens.load(Ordering::SeqCst),
        2,
        "멈춘 뒤 띄우지 않았다"
    );
    assert!(e.repo.join(&card.file).is_file());
}

#[test]
fn 구독_로그인이면_넘기기를_준비만_하고_한_번_누르면_시작한다() {
    let e = env("넘기기 준비", Some(RULES));
    let a = new_card(&e, "회원 가입 기획", "기획");
    let notes = finish(&e, a, "김 기획", "이 대표");
    assert!(
        notes.iter().any(|n| n.contains("넘길 준비를 했습니다")),
        "{notes:?}"
    );
    let h = e.s.store().handoff_from(a).unwrap().unwrap();
    assert_eq!((h.root_card, h.depth, h.state.as_str()), (a, 1, "ready"));
    let b = h.card;
    let Response::Card { card } = ok(&e, Request::CardShow { number: b }) else {
        panic!()
    };
    assert_eq!(card.role.as_deref(), Some("개발"));
    assert_eq!(card.state, Some(State::Waiting), "대기에 둔다");
    let node_b = card.node_id.expect("세션은 붙여 둔다");
    let ready = wait_ready(&e, 1);
    let r = &ready[0];
    assert_eq!(r.source, "handoff");
    assert_eq!(r.card, Some(b));
    assert_eq!(r.node_id, node_b);
    assert_eq!(r.auth, "inherit");
    assert!(r.message.contains("===== 맡은 카드"), "{}", r.message);
    assert!(r.message.contains("Dendra가 거절한다"), "{}", r.message);
    assert_eq!(r.options.permission_mode.as_deref(), Some("dontAsk"));
    assert!(
        card.log
            .iter()
            .any(|l| l.contains(&format!("시작 기다림(준비 {})", r.id))),
        "{:?}",
        card.log
    );
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(
        e.seen.opens.load(Ordering::SeqCst),
        0,
        "스스로 시작하지 않았다"
    );

    let p = e.repo.join("board").join("handoff.md");
    std::fs::write(&p, RULES.replace("- 비용(USD): 1", "- 비용(USD): 0")).unwrap();
    let m = err(&e, Request::ReadyStart { id: r.id, by: None });
    assert!(m.contains("멈춤 조건"), "{m}");
    assert_eq!(e.s.store().ready(r.id).unwrap().unwrap().state, "waiting");
    std::fs::write(&p, RULES.replace("- 기획 → 개발:", "- 기획 → 개발 (승인):")).unwrap();
    let m = err(&e, Request::ReadyStart { id: r.id, by: None });
    assert!(m.contains("(승인)"), "{m}");
    std::fs::write(&p, RULES).unwrap();
    let held = e.s.hold(node_b, &RunBy::person()).unwrap();
    let m = err(&e, Request::ReadyStart { id: r.id, by: None });
    drop(held);
    assert!(m.contains(&crate::session::busy(node_b)), "{m}");
    let still = e.s.store().ready(r.id).unwrap().unwrap();
    assert_eq!(
        (still.state.as_str(), still.decided_by.as_deref()),
        ("waiting", None)
    );
    let Response::Card { card } = ok(&e, Request::CardShow { number: b }) else {
        panic!()
    };
    assert_eq!(card.state, Some(State::Waiting), "{:?}", card.log);
    assert_eq!(e.s.store().handoff(b).unwrap().unwrap().state, "ready");
    let q = crate::session::lock(&e.s.queue).take();
    let m = err(&e, Request::ReadyStart { id: r.id, by: None });
    *crate::session::lock(&e.s.queue) = q;
    assert!(m.contains("다시 기다리게"), "{m}");
    let back = e.s.store().ready(r.id).unwrap().unwrap();
    assert_eq!(back.state, "waiting");
    assert!(
        back.last_error
            .as_deref()
            .unwrap_or_default()
            .contains("일꾼"),
        "{back:?}"
    );
    let Response::Card { card } = ok(&e, Request::CardShow { number: b }) else {
        panic!()
    };
    assert_eq!(card.state, Some(State::Waiting), "{:?}", card.log);
    assert_eq!(e.s.store().handoff(b).unwrap().unwrap().state, "ready");

    let Response::Started { node_id, notices } = ok(
        &e,
        Request::ReadyStart {
            id: r.id,
            by: Some("박 과장".into()),
        },
    ) else {
        panic!()
    };
    assert_eq!(node_id, node_b);
    assert!(
        notices.iter().any(|n| n.contains("진행으로")),
        "{notices:?}"
    );
    let rows = wait_ledger(&e, "person", 1);
    let row = &rows[0];
    assert_eq!(row.node_id, node_b);
    assert_eq!(row.requester, "박 과장");
    assert_eq!(
        row.run.cause_ref.as_deref(),
        Some(format!("카드 {a:03} → {b:03}(처음 카드 {a:03})에서 준비됨").as_str())
    );
    assert_eq!(row.run.auth.as_deref(), Some("login"));
    assert!(
        e.s.store()
            .ledger_list(None, None)
            .unwrap()
            .0
            .iter()
            .all(|r| r.cause != "handoff")
    );
    let o = e.seen.options.lock().unwrap()[0].clone();
    assert_eq!(o.permission_mode.as_deref(), Some("dontAsk"));
    assert!(o.no_prompts);
    assert_eq!(o.max_budget_cents, Some(100), "누를 때 다시 센 남은 비용");
    let Response::Card { card } = ok(&e, Request::CardShow { number: b }) else {
        panic!()
    };
    assert_eq!(card.state, Some(State::Doing));
    assert!(
        card.workers.contains(&format!("노드 {node_b}")),
        "{:?}",
        card.workers
    );
    let h = e.s.store().handoff(b).unwrap().unwrap();
    assert_eq!(h.state, "started");

    let worker = format!("노드 {node_b}");
    ok(
        &e,
        Request::CardCheck {
            number: b,
            index: 1,
            undo: false,
            seen: None,
            by: None,
        },
    );
    ok(&e, mv(b, "검토", &worker));
    let m = err(&e, mv(b, "완료", &worker));
    assert!(m.contains("작업한 쪽"), "{m}");
    let notes = match ok(&e, mv(b, "완료", "이 대표")) {
        Response::CardChange { change } => change.notices,
        _ => unreachable!(),
    };
    assert!(
        notes.iter().any(|n| n.contains("넘길 준비를 했습니다")),
        "{notes:?}"
    );
    let ready = wait_ready(&e, 1);
    assert_eq!(ready.len(), 1);
    assert_eq!(e.s.store().handoff_from(b).unwrap().unwrap().depth, 2);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(e.seen.opens.load(Ordering::SeqCst), 1);
}

#[test]
fn 프로세스를_모르면_민감한_요청은_거절하고_턴_안의_예약과_트리거도_거절한다() {
    let e = env("모를 때 닫기", None);
    let card = new_card(&e, "모르는 쪽", "비서");
    let mv = |to: &str| Request::CardMove {
        number: card,
        to: to.into(),
        by: Some("이 대표".into()),
        reason: None,
        waiting: None,
    };
    let trigger = Request::Trigger {
        from: "웹훅".into(),
        node_id: None,
        card: Some(card),
        message: "x".into(),
    };
    for req in [
        mv("완료"),
        mv("검토"),
        mv("진행"),
        Request::CardCheck {
            number: card,
            index: 1,
            undo: false,
            seen: None,
            by: None,
        },
        Request::ReadyStart { id: 1, by: None },
        Request::ReadySkip { id: 1, by: None },
        Request::WebOpen,
        schedule(card, "+1h"),
        trigger.clone(),
    ] {
        let m = crate::in_turn::guard(&req, &e.s, None).unwrap_err();
        assert!(m.contains("확인할 수 없어"), "{req:?}: {m}");
        assert!(
            crate::in_turn::guard(&req, &e.s, Some(&[]))
                .unwrap()
                .is_none()
        );
    }
    for req in [Request::CardList { state: None }, Request::ScheduleList] {
        assert!(
            crate::in_turn::guard(&req, &e.s, None).unwrap().is_none(),
            "{req:?}"
        );
    }
    let m = crate::in_turn::guard(&schedule(card, "+1h"), &e.s, Some(&[7])).unwrap_err();
    assert!(m.contains("예약을 걸지 않습니다"), "{m}");
    let m = crate::in_turn::guard(&trigger, &e.s, Some(&[7])).unwrap_err();
    assert!(m.contains("트리거를 받지 않습니다"), "{m}");
    let send = |options: dendra_core::adapter::TurnOptions| Request::SessionSend {
        node_id: 8,
        message: "x".into(),
        options,
    };
    let plain = dendra_core::adapter::TurnOptions::default;
    for (wide, what) in [
        (
            dendra_core::adapter::TurnOptions {
                allowed_tools: vec!["Bash".into()],
                ..plain()
            },
            "--allowed-tools",
        ),
        (
            dendra_core::adapter::TurnOptions {
                permission_mode: Some("bypassPermissions".into()),
                ..plain()
            },
            "권한 방식",
        ),
        (
            dendra_core::adapter::TurnOptions {
                permission_mode: Some("dontAsk".into()),
                ..plain()
            },
            "권한 방식",
        ),
        (
            dendra_core::adapter::TurnOptions {
                tools: Some("Bash,Edit".into()),
                ..plain()
            },
            "도구 목록",
        ),
    ] {
        let req = send(wide);
        let m = crate::in_turn::guard(&req, &e.s, Some(&[7])).unwrap_err();
        assert!(m.contains(what) && m.contains("넓힐 수"), "{req:?}: {m}");
        assert!(crate::in_turn::guard(&req, &e.s, Some(&[7, 3])).is_err());
        assert!(
            crate::in_turn::guard(&req, &e.s, Some(&[]))
                .unwrap()
                .is_none()
        );
    }
    for ok in [
        plain(),
        dendra_core::adapter::TurnOptions {
            model: Some("haiku".into()),
            max_budget_cents: Some(5),
            no_prompts: true,
            ..plain()
        },
    ] {
        let req = send(ok);
        assert!(
            crate::in_turn::guard(&req, &e.s, Some(&[7]))
                .unwrap()
                .is_none(),
            "{req:?}"
        );
    }
}

#[test]
fn 예약은_기본_비용_상한을_주고_사람_없는_예약은_하루_상한에서_멈춘다() {
    let e = env("예약 상한", None);
    e.seen.keys.lock().unwrap().push("ANTHROPIC_API_KEY");
    let p = e.repo.join("company").join("rules").join("unattended.md");
    let t = std::fs::read_to_string(&p)
        .unwrap()
        .replace("- 하루 예약 횟수: 20", "- 하루 예약 횟수: 1")
        .replace("- 예약 한 번 비용(USD): 0.5", "- 예약 한 번 비용(USD): 0.3");
    std::fs::write(&p, t).unwrap();
    let card = new_card(&e, "매일 정리", "비서");
    let api = |budget: Option<&str>| {
        let mut r = schedule(card, "+1s");
        if let Request::ScheduleAdd {
            auth, budget_usd, ..
        } = &mut r
        {
            *auth = Some("api_key".into());
            *budget_usd = budget.map(str::to_string);
        }
        r
    };
    let Response::Schedules { schedules, .. } = ok(&e, api(None)) else {
        panic!()
    };
    assert_eq!(schedules[0].max_budget_cents, Some(30), "기본 한 번 비용");
    let first = schedules[0].id;
    let rows = wait_ledger(&e, "schedule", 1);
    assert_eq!(rows[0].run.cause_ref, Some(format!("예약 {first}")));
    assert_eq!(e.seen.options.lock().unwrap()[0].max_budget_cents, Some(30));
    let Response::Schedules { schedules, .. } = ok(&e, api(Some("0.05"))) else {
        panic!()
    };
    let done = wait_outcome(&e, schedules[0].id);
    let o = done.last_outcome.unwrap();
    assert!(o.contains("하루 상한 1번"), "{o}");
    assert_eq!(done.last_ledger_id, None);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(e.seen.opens.load(Ordering::SeqCst), 1);
    e.seen.keys.lock().unwrap().clear();
    ok(&e, schedule(card, "+1s"));
    let ready = wait_ready(&e, 1);
    assert_eq!(ready[0].options.max_budget_cents, Some(5));
}

#[test]
fn 횟수와_만료에_닿은_예약은_꺼지고_까닭이_남는다() {
    let e = env("예약 상한 횟수 만료", None);
    e.seen.keys.lock().unwrap().push("ANTHROPIC_API_KEY");
    let card = new_card(&e, "매시 점검", "비서");
    let capped = |max_runs: Option<u32>, expires: Option<&str>| {
        let mut r = schedule(card, "+1s");
        if let Request::ScheduleAdd {
            auth,
            every,
            max_runs: m,
            expires: x,
            ..
        } = &mut r
        {
            *auth = Some("api_key".into());
            *every = Some("10m".into());
            *m = max_runs;
            *x = expires.map(str::to_string);
        }
        r
    };
    assert!(err(&e, capped(Some(0), None)).contains("1 이상"));
    let mut once = capped(Some(2), None);
    if let Request::ScheduleAdd { every, .. } = &mut once {
        *every = None;
    }
    assert!(err(&e, once).contains("반복(--every) 예약에만"));
    assert!(err(&e, capped(None, Some("2000-01-01"))).contains("첫 실행 시각보다 앞"));
    assert!(err(&e, capped(None, Some("내일"))).contains("만료(--expires)"));

    let Response::Schedules {
        schedules, notices, ..
    } = ok(&e, capped(Some(1), None))
    else {
        panic!()
    };
    let one = &schedules[0];
    assert_eq!((one.max_runs, one.runs), (Some(1), 0));
    assert!(
        notices.iter().any(|n| n.contains("지우지 않습니다")),
        "{notices:?}"
    );
    let rows = wait_ledger(&e, "schedule", 1);
    assert_eq!(rows[0].run.cause_ref, Some(format!("예약 {}", one.id)));
    let done = wait_outcome(&e, one.id);
    assert_eq!(
        done.last_outcome.as_deref(),
        Some("completed · 횟수 상한 1번에 닿아 껐다")
    );
    assert_eq!((done.runs, done.next_at.as_deref()), (1, None));
    assert_eq!(done.last_ledger_id, Some(rows[0].id));

    let mut far = capped(None, Some("2999-12-31"));
    if let Request::ScheduleAdd { at, .. } = &mut far {
        *at = "+1h".into();
    }
    let Response::Schedules { schedules, .. } = ok(&e, far) else {
        panic!()
    };
    let far = schedules[0].expires_at.clone().unwrap();
    assert!(
        far.starts_with("2999-12-31T") || far.starts_with("3000-01-01T"),
        "{far}"
    );
    ok(
        &e,
        Request::ScheduleRemove {
            id: schedules[0].id,
        },
    );
    let Response::Schedules { schedules, .. } = ok(&e, capped(None, Some("+30s"))) else {
        panic!()
    };
    let exp = &schedules[0];
    let done = wait_outcome(&e, exp.id);
    let o = done.last_outcome.unwrap();
    assert!(o.starts_with("completed · 만료 시각 "), "{o}");
    assert!(done.off_reason.unwrap().ends_with("에 닿아 껐다"));
    assert_eq!(done.next_at, None);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(e.seen.opens.load(Ordering::SeqCst), 2);

    let Response::Schedules { schedules, .. } = ok(&e, Request::ScheduleList) else {
        panic!()
    };
    let ids: Vec<i64> = schedules.iter().map(|s| s.id).collect();
    assert!(ids.contains(&one.id) && ids.contains(&exp.id), "{ids:?}");
}

#[test]
fn 구독_로그인은_사람_없이_시작하는_길이_없다() {
    let e = env("마지막 둑", None);
    let card = new_card(&e, "매일 정리", "비서");
    let node = match ok(
        &e,
        Request::CardSession {
            number: card,
            cwd: None,
        },
    ) {
        Response::CardSession { node, .. } => node.id,
        other => panic!("{other:?}"),
    };
    for cause in ["schedule", "handoff"] {
        let by = RunBy {
            cause,
            cause_ref: Some("시험".into()),
            auth: AuthWant::Inherit,
            requester: None,
            via: Vec::new(),
            slot: None,
            tree: None,
        };
        let m =
            e.s.send_as(node, "정리한다", &TurnOptions::default(), &by, &|_| {})
                .unwrap_err();
        assert!(
            m.contains("구독 로그인으로는 사람 없이 시작하지 않습니다"),
            "{m}"
        );
    }
    assert_eq!(e.seen.opens.load(Ordering::SeqCst), 0);
    let rows = wait_ledger(&e, "schedule", 1);
    assert_eq!(rows[0].outcome, "not_started");
}

#[test]
fn 비용_상한에_닿으면_넘기지_않고_묻는다() {
    let rules = RULES.replace("- 비용(USD): 1", "- 비용(USD): 0.02");
    let e = env("넘기기 비용", Some(&rules));
    let a = new_card(&e, "가격표 기획", "기획");
    let node = match ok(
        &e,
        Request::CardSession {
            number: a,
            cwd: None,
        },
    ) {
        Response::CardSession { node, .. } => node.id,
        other => panic!("{other:?}"),
    };
    *e.seen.cost.lock().unwrap() = Some(0.006);
    e.s.send(node, "기획한다", &TurnOptions::default()).unwrap();
    let fork = e.s.fork(node, "갈래", None, None).unwrap();
    e.s.send(fork.id, "더 기획한다", &TurnOptions::default())
        .unwrap();
    let notes = finish(&e, a, &format!("노드 {node}"), "이 대표");
    assert!(
        notes.iter().any(|n| n.contains("넘기기를 멈췄습니다")),
        "{notes:?}"
    );
    let h = e.s.store().handoff_from(a).unwrap().unwrap();
    assert_eq!(h.state, "stopped");
    assert!(h.note.contains("$0.02이(가) 상한 $0.02"), "{}", h.note);
    assert_eq!(
        e.seen.opens.load(Ordering::SeqCst),
        2,
        "넘긴 세션은 띄우지 않았다"
    );
    let (list, _) = e.s.store().ledger_list(None, None).unwrap();
    assert_eq!(list[0].cause, "person");
}

#[test]
fn 규칙이_없거나_역할이_맞지_않으면_넘기지_않는다() {
    let e = env("넘기기 없음", None);
    let a = new_card(&e, "기획", "기획");
    let notes = finish(&e, a, "김 기획", "이 대표");
    assert!(notes.iter().all(|n| !n.contains("넘기")), "{notes:?}");
    assert!(e.s.store().handoffs().unwrap().is_empty());

    let e = env("넘기기 역할 다름", Some(RULES));
    let a = new_card(&e, "운영 점검", "운영");
    finish(&e, a, "김 운영", "이 대표");
    assert!(e.s.store().handoffs().unwrap().is_empty());
}

fn deny_of(p: &dendra_core::adapter::SessionProfile) -> Vec<String> {
    let v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(p.settings_file.as_ref().unwrap()).unwrap())
            .unwrap();
    v["permissions"]["deny"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn 사람_없는_실행과_넘기기에도_역할_권한이_걸린다() {
    let e = env_opts("역할 권한", Some(RULES), true);
    e.seen.keys.lock().unwrap().push("ANTHROPIC_API_KEY");
    for (dir, title, grant) in [
        ("plan", "기획", "읽기만"),
        ("dev", "개발", "작업 폴더 안의 코드 수정과 시험 실행"),
    ] {
        let d = e.repo.join("roles").join(dir);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(
            d.join("role.md"),
            format!(
                "---\nkind: fact\n---\n# {title}\n\n- 담당: {title}\n- 권한: {grant}\n- 구독 범위: 미정\n"
            ),
        )
        .unwrap();
    }
    git(&e.repo, &["add", "-A"]);
    git(&e.repo, &["commit", "-q", "-m", "역할"]);

    let a = new_card(&e, "회원 가입 기획", "기획");
    let mut r = schedule(a, "+1s");
    if let Request::ScheduleAdd { auth, .. } = &mut r {
        *auth = Some("api_key".into());
    }
    ok(&e, r);
    wait_ledger(&e, "schedule", 1);
    let p = e.seen.profiles.lock().unwrap()[0].clone();
    let deny = deny_of(&p);
    for t in [
        "Edit",
        "Write",
        "NotebookEdit",
        "Bash",
        "PowerShell",
        "WebFetch",
        "mcp__*",
    ] {
        assert!(deny.iter().any(|d| d == t), "{t}: {deny:?}");
        assert!(p.disallowed_tools.iter().any(|d| d == t), "{t}");
    }
    let dir = dendra_core::paths::final_path(p.settings_file.as_ref().unwrap().parent().unwrap())
        .unwrap();
    let want = format!("Edit({}/**)", dendra_core::law::perm_path(&dir));
    assert!(deny.contains(&want), "{want}: {deny:?}");
    let node_a = match ok(&e, Request::CardShow { number: a }) {
        Response::Card { card } => card.node_id.unwrap(),
        other => panic!("{other:?}"),
    };
    match ok(
        &e,
        Request::Roles {
            node: Some(node_a),
            role: None,
            card: None,
        },
    ) {
        Response::Roles { node: Some(v), .. } => {
            assert_eq!(v.role, "역할 기획");
            assert_eq!(v.effective, dendra_core::law::Grants::READ_ONLY);
        }
        other => panic!("{other:?}"),
    }

    finish(&e, a, "김 기획", "이 대표");
    wait_ledger(&e, "handoff", 1);
    let p = e.seen.profiles.lock().unwrap()[1].clone();
    let deny = deny_of(&p);
    for t in ["Edit", "Write"] {
        assert!(!deny.iter().any(|d| d == t), "{t}: {deny:?}");
    }
    let tools = p.tools.as_ref().unwrap();
    if cfg!(windows) {
        for t in ["Bash", "PowerShell"] {
            assert!(deny.iter().any(|d| d == t), "{t}: {deny:?}");
        }
        assert_eq!(
            p.disallowed_tools,
            [
                "Bash",
                "PowerShell",
                "Monitor",
                "WebFetch",
                "WebSearch",
                "mcp__*"
            ]
        );
        assert!(!p.low);
        assert!(!tools.iter().any(|t| t == "Bash") && tools.iter().any(|t| t == "Edit"));
    } else {
        for t in ["Bash", "PowerShell"] {
            assert!(!deny.iter().any(|d| d == t), "{t}: {deny:?}");
        }
        assert_eq!(p.disallowed_tools, ["WebFetch", "WebSearch", "mcp__*"]);
        assert!(tools.iter().any(|t| t == "Bash") && tools.iter().any(|t| t == "Edit"));
    }
    assert!(!tools.iter().any(|t| t == "SendMessage" || t == "WebFetch"));
    let prompt = std::fs::read_to_string(p.append_prompt_file.as_ref().unwrap()).unwrap();
    assert!(prompt.contains("권한 기준: 역할 개발."), "{prompt}");
}

#[test]
fn 역할_없음은_작업_폴더_쓰기만이고_읽지_못하면_닫고_턴_안의_보내기는_넓히지_못한다() {
    use dendra_core::law::{Grants, NO_ROLE_NAME};
    let e = env_opts("역할 없음과 닫힘", Some(RULES), true);
    let d = e.repo.join("roles").join("plan");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("role.md"), "# 기획\n\n- 권한: 읽기만\n").unwrap();
    git(&e.repo, &["add", "-A"]);
    git(&e.repo, &["commit", "-q", "-m", "역할"]);
    let node_of = |number: u32| match ok(&e, Request::CardSession { number, cwd: None }) {
        Response::CardSession { node, .. } => node.id,
        other => panic!("{other:?}"),
    };
    let plan = node_of(new_card(&e, "회원 가입 기획", "기획"));
    let Response::CardChange { change } = ok(
        &e,
        Request::CardNew {
            title: "역할 없는 일".into(),
            service: None,
            feature: None,
            role: None,
            conditions: vec!["끝났다".into()],
            body: None,
            requester: Some("대표".into()),
        },
    ) else {
        panic!()
    };
    let free_card = change.cards[0].number;
    let free = node_of(free_card);
    let repo = Some(e.repo.as_path());
    let law = e.s.role_law(free, repo);
    assert_eq!(law.grants, Grants::NO_ROLE);
    assert_eq!(law.label(), NO_ROLE_NAME);
    assert_eq!(e.s.role_law(plan, repo).grants, Grants::READ_ONLY);

    let send = |to: i64| Request::SessionSend {
        node_id: to,
        message: "이어서 해".into(),
        options: Default::default(),
    };
    let err = crate::in_turn::guard(&send(free), &e.s, Some(&[plan])).unwrap_err();
    assert!(err.contains("넓어"), "{err}");
    assert!(crate::in_turn::guard(&send(plan), &e.s, Some(&[free])).is_ok());

    let cards = e.repo.join("board").join("cards");
    let file = std::fs::read_dir(&cards)
        .unwrap()
        .flatten()
        .map(|f| f.path())
        .find(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(&format!("{free_card:03}-"))
        })
        .unwrap();
    let mut broken = format!("# 역할 없는 일\n\n- 노드: {free}\n- 상태: ").into_bytes();
    broken.extend([0xff, 0xfe, b'\n']);
    std::fs::write(&file, broken).unwrap();
    let law = e.s.role_law(free, repo);
    assert_eq!(law.grants, Grants::READ_ONLY, "{law:?}");
    assert!(law.roles[0].parsed.unknown[0].contains("깨짐"), "{law:?}");
    assert_eq!(e.s.role_law(plan, repo).grants, Grants::READ_ONLY);
}

#[test]
fn 닫힌_카드의_검토_세션도_읽기만이다() {
    use dendra_core::law::{Grants, NO_ROLE_NAME};
    let e = env_opts("닫힌 카드 검토", Some(RULES), true);
    let repo = Some(e.repo.as_path());
    let Response::CardChange { change } = ok(
        &e,
        Request::CardNew {
            title: "검토할 일".into(),
            service: None,
            feature: None,
            role: None,
            conditions: vec!["끝났다".into()],
            body: None,
            requester: Some("대표".into()),
        },
    ) else {
        panic!()
    };
    let number = change.cards[0].number;
    let work = match ok(&e, Request::CardSession { number, cwd: None }) {
        Response::CardSession { node, .. } => node.id,
        other => panic!("{other:?}"),
    };
    let worker = format!("노드 {work}");
    ok(&e, mv(number, "진행", &worker));
    ok(
        &e,
        Request::CardCheck {
            number,
            index: 1,
            undo: false,
            seen: None,
            by: None,
        },
    );
    ok(&e, mv(number, "검토", &worker));
    let review = |role: Option<&str>| match ok(
        &e,
        Request::CardReview {
            number,
            fresh: true,
            role: role.map(str::to_string),
        },
    ) {
        Response::CardSession { node, .. } => node.id,
        other => panic!("{other:?}"),
    };
    let plain = review(None);
    let secretary = review(Some("secretary"));
    let shown = |node: i64| match crate::roles::handle(&e.s, Some(node), None, None) {
        Response::Roles { node: Some(v), .. } => v.effective,
        other => panic!("{other:?}"),
    };
    let open: Vec<_> = [plain, secretary]
        .iter()
        .map(|&n| e.s.role_law(n, repo))
        .collect();
    for (law, n) in open.iter().zip([plain, secretary]) {
        assert_eq!(law.grants, Grants::READ_ONLY, "{law:?}");
        assert!(law.is_review(), "{law:?}");
        assert_eq!(shown(n), Grants::READ_ONLY);
    }
    assert_eq!(e.s.role_law(work, repo).grants, Grants::NO_ROLE);

    ok(&e, mv(number, "완료", "대표"));
    for (law, n) in open.iter().zip([plain, secretary]) {
        let closed = e.s.role_law(n, repo);
        assert_eq!(
            &closed, law,
            "닫힌 카드의 검토 세션도 열린 카드 때와 같은 법"
        );
        assert!(!closed.grants.write && !closed.grants.run && !closed.grants.outbound);
        assert_eq!(shown(n), Grants::READ_ONLY);
    }
    let law = e.s.role_law(work, repo);
    assert_eq!(law.grants, Grants::NO_ROLE);
    assert_eq!(law.label(), NO_ROLE_NAME);

    let cards = e.repo.join("board").join("cards");
    let file = std::fs::read_dir(&cards)
        .unwrap()
        .flatten()
        .map(|f| f.path())
        .find(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(&format!("{number:03}-"))
        })
        .unwrap();
    let mut broken = format!("# 검토할 일\n\n- 검토 세션: 노드 {plain}\n- 상태: ").into_bytes();
    broken.extend([0xff, 0xfe, b'\n']);
    std::fs::write(&file, broken).unwrap();
    let law = e.s.role_law(plain, repo);
    assert_eq!(law.grants, Grants::READ_ONLY, "{law:?}");
    assert!(law.roles[0].parsed.unknown[0].contains("깨짐"), "{law:?}");
}

#[test]
fn 검토_노드의_fork와_카드_파일이_지워진_검토_노드도_읽기만이다() {
    use dendra_core::law::Grants;
    let e = env_opts("검토 노드 fork 자식", Some(RULES), true);
    let repo = Some(e.repo.as_path());
    let Response::CardChange { change } = ok(
        &e,
        Request::CardNew {
            title: "지울 카드".into(),
            service: None,
            feature: None,
            role: None,
            conditions: vec!["끝났다".into()],
            body: None,
            requester: Some("대표".into()),
        },
    ) else {
        panic!()
    };
    let number = change.cards[0].number;
    let work = match ok(&e, Request::CardSession { number, cwd: None }) {
        Response::CardSession { node, .. } => node.id,
        other => panic!("{other:?}"),
    };
    let worker = format!("노드 {work}");
    ok(&e, mv(number, "진행", &worker));
    ok(
        &e,
        Request::CardCheck {
            number,
            index: 1,
            undo: false,
            seen: None,
            by: None,
        },
    );
    ok(&e, mv(number, "검토", &worker));
    let review = match ok(
        &e,
        Request::CardReview {
            number,
            fresh: true,
            role: None,
        },
    ) {
        Response::CardSession { node, .. } => node.id,
        other => panic!("{other:?}"),
    };
    for n in [review, work] {
        e.s.send(n, "살펴본다", &TurnOptions::default()).unwrap();
    }
    let child = e.s.fork(review, "사람이 가른 검토", None, None).unwrap().id;
    let work_child = e.s.fork(work, "사람이 가른 작업", None, None).unwrap().id;
    for n in [review, child] {
        assert_eq!(e.s.role_law(n, repo).grants, Grants::READ_ONLY, "{n}");
    }
    assert_eq!(e.s.role_law(work_child, repo).grants, Grants::NO_ROLE);
    let cards = e.repo.join("board").join("cards");
    for f in std::fs::read_dir(&cards).unwrap().flatten() {
        if f.file_name()
            .to_string_lossy()
            .starts_with(&format!("{number:03}-"))
        {
            std::fs::remove_file(f.path()).unwrap();
        }
    }
    for n in [review, child] {
        let law = e.s.role_law(n, repo);
        assert_eq!(law.grants, Grants::READ_ONLY, "{n}: {law:?}");
        assert!(law.is_review(), "{law:?}");
    }
    assert_eq!(e.s.role_law(work, repo).grants, Grants::NO_ROLE);
}

#[test]
fn 검토자_칸의_번호만으로는_턴_안에서_검토자가_아니다() {
    let e = env_opts("검토자 번호 겹침", Some(RULES), true);
    let Response::CardChange { change } = ok(
        &e,
        Request::CardNew {
            title: "겹친 번호".into(),
            service: None,
            feature: None,
            role: None,
            conditions: vec!["끝났다".into()],
            body: None,
            requester: Some("대표".into()),
        },
    ) else {
        panic!()
    };
    let number = change.cards[0].number;
    let work = match ok(&e, Request::CardSession { number, cwd: None }) {
        Response::CardSession { node, .. } => node.id,
        other => panic!("{other:?}"),
    };
    let worker = format!("노드 {work}");
    ok(&e, mv(number, "진행", &worker));
    ok(
        &e,
        Request::CardCheck {
            number,
            index: 1,
            undo: false,
            seen: None,
            by: None,
        },
    );
    ok(&e, mv(number, "검토", &worker));
    let review = match ok(
        &e,
        Request::CardReview {
            number,
            fresh: true,
            role: None,
        },
    ) {
        Response::CardSession { node, .. } => node.id,
        other => panic!("{other:?}"),
    };
    let add = |parent: Option<i64>, title: &str| {
        e.s.store()
            .add_node(&dendra_core::store::NewNode {
                parent_id: parent,
                kind: "card".into(),
                title: title.into(),
            })
            .unwrap()
            .id
    };
    let stranger = add(None, "남의 노드");
    let other = add(Some(work), "다른 카드의 검토");
    e.s.store()
        .set_setting(&format!("review_node:{other}"), "999")
        .unwrap();
    let legacy = add(Some(work), "예전 검토");
    let cards = e.repo.join("board").join("cards");
    let file = std::fs::read_dir(&cards)
        .unwrap()
        .flatten()
        .find(|f| {
            f.file_name()
                .to_string_lossy()
                .starts_with(&format!("{number:03}-"))
        })
        .unwrap()
        .path();
    let text = std::fs::read_to_string(&file).unwrap();
    let line = text
        .lines()
        .find(|l| l.contains("검토 세션") && l.contains(&format!("노드 {review}")))
        .unwrap()
        .to_string();
    let orig = text.clone();
    let text = text.replace(
        &line,
        &format!("{line}, 노드 {stranger}, 노드 {other}, 노드 {legacy}"),
    );
    std::fs::write(&file, text).unwrap();
    let card = match ok(&e, Request::CardShow { number }) {
        Response::Card { card } => card,
        other => panic!("{other:?}"),
    };
    for n in [review, other, legacy] {
        assert!(card.reviewers.contains(&n), "{n}: {:?}", card.reviewers);
    }
    assert!(!card.reviewers.contains(&stranger), "{:?}", card.reviewers);
    let note = Request::CardNote {
        number,
        text: "확인함".into(),
        by: None,
    };
    for n in [stranger, other] {
        let why = crate::in_turn::guard(&note, &e.s, Some(&[n])).unwrap_err();
        assert!(why.contains("검토 세션이 아닙니다"), "{n}: {why}");
        let why =
            crate::in_turn::guard(&mv(number, "완료", &format!("노드 {n}")), &e.s, Some(&[n]))
                .unwrap_err();
        assert!(why.contains("검토 세션이 아닙니다"), "{n}: {why}");
    }
    for n in [review, legacy] {
        crate::in_turn::guard(&note, &e.s, Some(&[n])).unwrap();
    }
    std::fs::write(&file, orig).unwrap();
    e.s.send(review, "살펴본다", &TurnOptions::default())
        .unwrap();
    let key = format!("review_node:{review}");
    e.s.store().set_setting(&key, "").unwrap();
    let again = match ok(
        &e,
        Request::CardReview {
            number,
            fresh: false,
            role: None,
        },
    ) {
        Response::CardSession { node, .. } => node.id,
        other => panic!("{other:?}"),
    };
    assert_eq!(again, review);
    assert_eq!(
        e.s.store().setting(&key).unwrap().as_deref(),
        Some(format!("{number:03}").as_str())
    );
}

#[test]
fn 사람이_작업_세션에_일을_보내면_대기_카드가_진행으로_간다() {
    let e = env_opts("첫 보내기 진행", None, true);
    let node_of = |number: u32| match ok(&e, Request::CardSession { number, cwd: None }) {
        Response::CardSession { node, .. } => node.id,
        other => panic!("{other:?}"),
    };
    let state = |number: u32| match ok(&e, Request::CardShow { number }) {
        Response::Card { card } => card,
        other => panic!("{other:?}"),
    };
    let new = |title: &str, conditions: Vec<String>| match ok(
        &e,
        Request::CardNew {
            title: title.into(),
            service: None,
            feature: None,
            role: None,
            conditions,
            body: None,
            requester: Some("대표".into()),
        },
    ) {
        Response::CardChange { change } => change.cards[0].number,
        other => panic!("{other:?}"),
    };
    let opts = TurnOptions::default();

    let a = new("환불 답장 초안", vec!["초안이 있다".into()]);
    let na = node_of(a);
    assert_eq!(state(a).state, Some(State::Waiting));
    let r =
        e.s.send_as(
            na,
            "카드를 해 줘",
            &opts,
            &crate::session::RunBy::person(),
            &|_| {},
        )
        .unwrap();
    assert!(
        r.notices[0].contains("진행으로 바꿨습니다"),
        "{:?}",
        r.notices
    );
    let c = state(a);
    assert_eq!(c.state, Some(State::Doing));
    assert!(c.workers.contains(&format!("노드 {na}")), "{:?}", c.workers);
    let log = c.log.join("\n");
    assert!(
        log.contains("사유: 사람이 이 카드의 작업 세션에 일을 보냄"),
        "{log}"
    );
    let (works, _) = crate::cards::roles_of(&e.s, na);
    assert!(crate::cards::waiting_works(&e.s, &works).is_empty());
    let r =
        e.s.send_as(
            na,
            "이어서",
            &opts,
            &crate::session::RunBy::person(),
            &|_| {},
        )
        .unwrap();
    assert!(
        r.notices.iter().all(|n| !n.contains("진행으로")),
        "{:?}",
        r.notices
    );

    let b = new("조건 없는 일", Vec::new());
    let nb = node_of(b);
    e.s.send_as(
        nb,
        "해 줘",
        &opts,
        &crate::session::RunBy::person(),
        &|_| {},
    )
    .unwrap();
    assert_eq!(state(b).state, Some(State::Waiting));
    let (works, _) = crate::cards::roles_of(&e.s, nb);
    assert_eq!(crate::cards::waiting_works(&e.s, &works), [b]);
    let edit = |number: u32, conditions: Vec<&str>| Request::CardEdit {
        number,
        title: None,
        conditions: Some(conditions.into_iter().map(String::from).collect()),
        by: Some("대표".into()),
        seen: None,
    };
    let Response::CardChange { change } = ok(&e, edit(b, vec!["안내문이 있다"])) else {
        panic!()
    };
    assert!(
        change
            .notices
            .iter()
            .any(|n| n.contains("완료 조건이 생겨 카드") && n.contains("진행으로 바꿨습니다")),
        "{:?}",
        change.notices
    );
    assert_eq!(change.cards[0].state, Some(State::Doing));
    let c = state(b);
    assert_eq!(c.state, Some(State::Doing));
    assert!(c.workers.contains(&format!("노드 {nb}")), "{:?}", c.workers);
    assert!(
        c.log
            .join("\n")
            .contains("사유: 사람이 이 카드의 작업 세션에 일을 보냈고 완료 조건이 생김"),
        "{:?}",
        c.log
    );
    let Response::CardChange { change } = ok(&e, edit(b, vec!["안내문이 있다", "날짜가 맞다"]))
    else {
        panic!()
    };
    assert!(
        change.notices.iter().all(|n| !n.contains("진행으로")),
        "{:?}",
        change.notices
    );
    let d = new("아직 보내지 않은 일", Vec::new());
    let _nd = node_of(d);
    ok(&e, edit(d, vec!["끝났다"]));
    assert_eq!(state(d).state, Some(State::Waiting));

    let c3 = new("다른 일", vec!["끝났다".into()]);
    let nc = node_of(c3);
    let via = crate::session::RunBy {
        via: vec![na],
        ..crate::session::RunBy::person()
    };
    e.s.send_as(nc, "맡긴 일", &opts, &via, &|_| {}).unwrap();
    assert_eq!(state(c3).state, Some(State::Waiting));
    let sched = crate::session::RunBy {
        cause: "schedule",
        auth: AuthWant::ApiKey,
        ..crate::session::RunBy::person()
    };
    e.seen.keys.lock().unwrap().push("ANTHROPIC_API_KEY");
    let _ = e.s.send_as(nc, "예약", &opts, &sched, &|_| {});
    assert_eq!(state(c3).state, Some(State::Waiting));
    let f = new("맡긴 일만 받은 일", Vec::new());
    let nf = node_of(f);
    let in_turn = crate::session::RunBy {
        via: vec![na],
        cause_ref: Some(format!("노드 {na}의 에이전트 턴 안에서 보냄")),
        ..crate::session::RunBy::person()
    };
    e.s.send_as(nf, "맡긴 일", &opts, &in_turn, &|_| {})
        .unwrap();
    ok(&e, edit(f, vec!["끝났다"]));
    assert_eq!(state(f).state, Some(State::Waiting));
    let g = new("띄우지 못한 일", Vec::new());
    let ng = node_of(g);
    e.s.store()
        .add_ledger(&dendra_core::store::NewLedgerEntry {
            requested_at: "2026-12-21T00:00:00.000Z".into(),
            request: "해 줘".into(),
            requester: "대표".into(),
            node_id: ng,
            turn_id: None,
            session_id: None,
            duration_ms: None,
            wall_ms: 0,
            usage: None,
            cost_usd: None,
            cost_base_usd: None,
            cost_base_unread: false,
            files: Vec::new(),
            git_checked: false,
            outcome: "not_started".into(),
            is_error: true,
            result_text: "띄우지 못함".into(),
            run: dendra_core::store::LedgerRun::default(),
            card_actions: Vec::new(),
        })
        .unwrap();
    assert!(!e.s.store().person_sent(ng).unwrap());
    ok(&e, edit(g, vec!["끝났다"]));
    assert_eq!(state(g).state, Some(State::Waiting));

    ok(
        &e,
        Request::CardCheck {
            number: a,
            index: 1,
            undo: false,
            seen: None,
            by: None,
        },
    );
    ok(&e, mv(a, "검토", &format!("노드 {na}")));
    assert_eq!(state(a).state, Some(State::Review));
    let (works, _) = crate::cards::roles_of(&e.s, na);
    assert_eq!(crate::cards::review_works(&e.s, &works), [a]);
    let closing = format!("검토 중인 카드 {a:03}: 결과가 괜찮으면 답 아래에서");
    let r = e.s.send_asking(na, "고쳐 주세요", &opts, &|_| {}).unwrap();
    assert!(
        r.notices.iter().any(|n| n.starts_with(&closing)
            && n.ends_with("답 아래에서 끝내시면 됩니다.")
            && !n.contains("(는)")),
        "{:?}",
        r.notices
    );
    assert!(
        crate::cards::closing_notes(&e.s, na, "…\"완료로 옮기기\"를 누르시면 됩니다.").is_empty()
    );
    assert_eq!(
        crate::cards::closing_notes(&e.s, na, "고쳤습니다.").len(),
        1
    );
    let r =
        e.s.send_as(
            na,
            "고쳐 주세요",
            &opts,
            &crate::session::RunBy::person(),
            &|_| {},
        )
        .unwrap();
    assert!(
        r.notices.iter().all(|n| !n.starts_with(&closing)),
        "{:?}",
        r.notices
    );
    assert!(crate::cards::closing_notes(&e.s, nb, "했습니다.").is_empty());
}

#[test]
fn 조건이_빈_카드에_완료_조건을_제안하고_받아들이면_사라진다() {
    let e = env("조건 제안", None);
    let show = |number: u32| match ok(&e, Request::CardShow { number }) {
        Response::Card { card } => card,
        other => panic!("{other:?}"),
    };
    let Response::CardChange { change } = ok(
        &e,
        Request::CardNew {
            title: "조건 없는 안내문".into(),
            service: None,
            feature: None,
            role: None,
            conditions: Vec::new(),
            body: None,
            requester: Some("대표".into()),
        },
    ) else {
        panic!()
    };
    let n = change.cards[0].number;
    let path = e.repo.join(&change.cards[0].file);
    let propose = |conditions: Vec<&str>| Request::CardPropose {
        number: n,
        conditions: conditions.into_iter().map(String::from).collect(),
    };
    let node = match ok(
        &e,
        Request::CardSession {
            number: n,
            cwd: None,
        },
    ) {
        Response::CardSession { node, .. } => node.id,
        other => panic!("{other:?}"),
    };
    let req = propose(vec!["가"]);
    assert_eq!(crate::in_turn::guard(&req, &e.s, Some(&[node])), Ok(None));
    let m = crate::in_turn::guard(&req, &e.s, Some(&[node + 100])).unwrap_err();
    assert!(m.contains("제안하지"), "{m}");
    let file = std::fs::read_to_string(&path).unwrap();

    for (bad, why) in [
        (vec![], "하나 이상"),
        (vec!["  "], "하나 이상"),
        (vec!["가\n나"], ""),
    ] {
        let m = err(&e, propose(bad.clone()));
        assert!(m.contains(why), "{bad:?}: {m}");
    }
    assert!(err(&e, propose(vec!["가"; 31])).contains("30개"));
    let long = "가".repeat(501);
    assert!(err(&e, propose(vec![&long])).contains("500자"));

    let Response::CardChange { change } = ok(
        &e,
        propose(vec![" 안내문이 A4 한 장이다 ", "날짜와 장소가 적혀 있다"]),
    ) else {
        panic!()
    };
    assert_eq!(
        change.cards[0].proposed,
        ["안내문이 A4 한 장이다", "날짜와 장소가 적혀 있다"]
    );
    assert!(
        change.notices[0].contains("2개를 제안했습니다"),
        "{change:?}"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), file);
    let c = show(n);
    assert!(c.conditions.is_empty());
    assert_eq!(c.proposed.len(), 2);
    let Response::Cards { cards, .. } = ok(&e, Request::CardList { state: None }) else {
        panic!()
    };
    assert_eq!(
        cards.iter().find(|c| c.number == n).unwrap().proposed.len(),
        2
    );
    assert_eq!(crate::cards::proposed_works(&e.s, &[n, 999]), [n]);
    ok(&e, propose(vec!["안내문이 있다"]));
    assert_eq!(show(n).proposed, ["안내문이 있다"]);

    ok(
        &e,
        Request::CardEdit {
            number: n,
            title: None,
            conditions: Some(vec!["안내문이 있다".into()]),
            by: Some("대표".into()),
            seen: None,
        },
    );
    let c = show(n);
    assert_eq!(c.conditions.len(), 1);
    assert!(c.proposed.is_empty());
    assert!(crate::cards::proposed_works(&e.s, &[n]).is_empty());
    assert!(err(&e, propose(vec!["다른 조건"])).contains("이미 완료 조건이 있습니다"));
    ok(
        &e,
        Request::CardEdit {
            number: n,
            title: None,
            conditions: Some(Vec::new()),
            by: Some("대표".into()),
            seen: None,
        },
    );
    assert!(show(n).proposed.is_empty());

    let edit = |conditions: Vec<String>| Request::CardEdit {
        number: n,
        title: None,
        conditions: Some(conditions),
        by: Some("대표".into()),
        seen: None,
    };
    ok(&e, edit(vec!["안내문이 있다".into()]));
    ok(&e, mv(n, "진행", &format!("노드 {node}")));
    ok(
        &e,
        Request::CardCheck {
            number: n,
            index: 1,
            undo: false,
            seen: None,
            by: None,
        },
    );
    ok(&e, mv(n, "검토", &format!("노드 {node}")));
    ok(&e, edit(Vec::new()));
    ok(&e, propose(vec!["안내문이 있다"]));
    assert_eq!(show(n).proposed.len(), 1);
    ok(&e, mv(n, "완료", "대표"));
    let c = show(n);
    assert!(c.proposed.is_empty(), "닫힌 카드에는 제안을 싣지 않는다");
    assert!(
        c.log.iter().any(|l| l.contains("완료 조건 없이 완료했다.")),
        "{:?}",
        c.log
    );
    assert!(err(&e, propose(vec!["가"])).contains("닫혀"));
    let m = new_card(&e, "조건 있는 일", "기본");
    finish(&e, m, "노드 1", "대표");
    assert!(show(m).log.iter().all(|l| !l.contains("완료 조건 없이")));
}

#[test]
fn 새_카드의_한도와_네트워크_경로는_데몬이_거절한다() {
    let e = env("카드 106 한도", None);
    let new = |title: String, conditions: Vec<String>| Request::CardNew {
        title,
        service: None,
        feature: None,
        role: None,
        conditions,
        body: None,
        requester: None,
    };
    for (req, want) in [
        (new("가".repeat(501), Vec::new()), "500자"),
        (new("조건 많음".into(), vec!["하나".into(); 31]), "30개"),
        (new("긴 조건".into(), vec!["가".repeat(501)]), "500자"),
    ] {
        match ask(&e, req) {
            Response::Error { message } => assert!(message.contains(want), "{message}"),
            other => panic!("{other:?}"),
        }
    }
    for repo in [
        r"\\127.0.0.1\nonexist\x",
        r"\\.\C:\Windows",
        "//server/share",
    ] {
        match ask(
            &e,
            Request::ServiceAdd {
                name: "쇼핑".into(),
                repo: repo.into(),
            },
        ) {
            Response::Error { message } => {
                assert!(message.contains("네트워크"), "{repo}: {message}")
            }
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn 도는_것의_비용까지_세어_하루_상한을_넘지_않는다() {
    let e = env("잡아 둔 비용", None);
    let limits = dendra_core::board::unattended::ScheduleLimits {
        per_day: 20,
        per_day_cents: 100,
        per_run_cents: 60,
    };
    assert_eq!(reserve_schedule(&e.s, &limits, 60), Ok(60));
    assert_eq!(reserve_schedule(&e.s, &limits, 60), Ok(40));
    let m = reserve_schedule(&e.s, &limits, 60).unwrap_err();
    assert!(m.contains("하루 상한 $1.00"), "{m}");
    let ask = TurnOptions {
        max_budget_cents: Some(60),
        ..TurnOptions::default()
    };
    let r = crate::hr::again::one_call(&e.s, &limits, &ask, |_| -> Result<(), String> {
        panic!("상한에 닿았는데 불렀다")
    });
    assert!(r.is_err());
    release_schedule(&e.s, 40);
    let got = crate::hr::again::one_call(&e.s, &limits, &ask, |o| Ok(o.max_budget_cents));
    assert_eq!(got, Ok(Some(40)));
    release_schedule(&e.s, 60);
    assert_eq!(e.s.schedules_cents.load(Ordering::SeqCst), 0);
    assert_eq!(reserve_schedule(&e.s, &limits, 95), Ok(95));
    assert!(reserve_schedule(&e.s, &limits, 60).is_err());
}

#[test]
fn 다른_회사의_예약과_시작_기다림은_돌지_않는다() {
    let e = env("다른 회사 예약", None);
    let card = new_card(&e, "매일 정리", "비서");
    let Response::Schedules { schedules, .. } = ok(&e, schedule(card, "+1h")) else {
        panic!()
    };
    let far = schedules[0].clone();
    let id = {
        let st = e.s.store();
        let s = st
            .add_schedule(&NewSchedule {
                node_id: far.node_id,
                card: far.card,
                message: far.message,
                next_at: far.created_at,
                every_minutes: None,
                permission_mode: far.permission_mode,
                auth: far.auth,
                model: far.model,
                max_budget_cents: far.max_budget_cents,
                created_by: far.created_by,
                max_runs: None,
                expires_at: None,
            })
            .unwrap();
        st.set_setting(&company_key("schedule", s.id), "다른 회사")
            .unwrap();
        s.id
    };
    let done = wait_outcome(&e, id);
    let o = done.last_outcome.unwrap();
    assert!(o.contains("다른 회사에서 건 예약"), "{o}");
    assert!(e.s.store().ready_list(true).unwrap().is_empty());
    let Response::Schedules { schedules, .. } = ok(&e, schedule(card, "+1s")) else {
        panic!()
    };
    wait_outcome(&e, schedules[0].id);
    let r = wait_ready(&e, 1).remove(0);
    let key = company_key("ready", r.id);
    let mine = e.s.store().setting(&key).unwrap();
    assert!(mine.is_some());
    e.s.store().set_setting(&key, "다른 회사").unwrap();
    let m = start_ready(&e.s, r.id, None).unwrap_err();
    assert!(m.contains("다른 회사의 일입니다"), "{m}");
    assert_eq!(e.s.store().ready(r.id).unwrap().unwrap().state, "waiting");
}

#[test]
fn 뜨기_전에_끊긴_시작은_다시_기다린다() {
    let e = env("끊긴 시작", None);
    let card = new_card(&e, "매일 정리", "비서");
    ok(&e, schedule(card, "+1s"));
    let r = wait_ready(&e, 1).remove(0);
    e.s.store().decide_ready(r.id, "started", "김").unwrap();
    recover(&e.s);
    let back = e.s.store().ready(r.id).unwrap().unwrap();
    assert_eq!(back.state, "waiting");
    assert!(back.last_error.unwrap().contains("시작하기 전에"));
}
