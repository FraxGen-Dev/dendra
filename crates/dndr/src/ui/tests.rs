use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use dendra_core::adapter::{TurnOptions, Usage};
use dendra_core::board::{Card, Change, Condition, State};
use dendra_core::proto::hr::HrOp;
use dendra_core::proto::{Request, Response, SessionInfo, TurnReport};
use dendra_core::report::{self, Inputs};
use dendra_core::store::{AssistantMessage, LedgerEntry, LedgerSummary, Node, Turn};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;

use super::action::Api;
use super::app::{App, Dialog, Screen, Status};
use super::text::{Input, fit, pad, width, wrap};
use super::view;

// ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct FakeState {
    nodes: Vec<Node>,
    running: Vec<i64>,
    cards: Vec<Card>,
    turns: HashMap<i64, Vec<Turn>>,
    ledger: Vec<LedgerEntry>,
    calls: Vec<Request>,
    hr_stale: bool,
}

struct Fake {
    s: Mutex<FakeState>,
    gate_tx: Mutex<Sender<bool>>,
    gate_rx: Mutex<Receiver<bool>>,
    interrupt_hold: Mutex<Option<Receiver<()>>>,
    interrupt_fail: Mutex<Option<String>>,
    interrupt_late: Mutex<Option<Receiver<()>>>,
}

fn node(id: i64, parent: Option<i64>, kind: &str, title: &str) -> Node {
    Node {
        id,
        parent_id: parent,
        kind: kind.into(),
        title: title.into(),
        provider: Some("claude".into()),
        native_session_id: Some(format!("s-{id}")),
        fork_point: None,
        cwd: Some(format!(r"C:\작업 폴더\노드 {id}")),
        worktree: None,
        stage: None,
        status: None,
        created_at: "2026-12-13T00:00:00.000Z".into(),
        last_used_at: None,
    }
}

fn card(n: u32, title: &str, service: Option<&str>, state: State, conds: &[(&str, bool)]) -> Card {
    Card {
        number: n,
        file: format!("board/cards/{n:03}-x.md"),
        title: title.into(),
        service: service.map(str::to_string),
        feature: None,
        requester: Some("대표".into()),
        state: Some(state),
        state_text: state.as_str().into(),
        role: None,
        node_id: None,
        workers: Vec::new(),
        reviewers: Vec::new(),
        conditions: conds
            .iter()
            .map(|(t, c)| Condition {
                text: t.to_string(),
                checked: *c,
            })
            .collect(),
        log: vec!["- 2026-12-13: 만들었다. 요청자 대표.".into()],
        todo: String::new(),
        log_short: Vec::new(),
        notes: String::new(),
        worker_nodes: Vec::new(),
        proposed: Vec::new(),
        waiting: None,
        sync: None,
        node_label: None,
        assignee: None,
        warnings: Vec::new(),
    }
}

impl Fake {
    fn new() -> Arc<Fake> {
        let (tx, rx) = channel();
        let mut s = FakeState::default();
        let mut wt = node(
            3,
            Some(1),
            "card",
            "카드 002 한글 제목이 아주 긴 카드의 세션 노드",
        );
        wt.worktree = Some(r"C:\데이터 폴더\worktrees\결제\002".into());
        s.nodes = vec![
            node(1, None, "company", "회사"),
            node(2, Some(1), "service", "결제 서비스"),
            wt,
            node(4, None, "request", "abc"),
        ];
        s.nodes[3].native_session_id = None;
        s.nodes[3].cwd = None;
        s.running = vec![2];
        s.cards = vec![
            card(
                1,
                "대기 카드",
                Some("결제"),
                State::Waiting,
                &[("가", false)],
            ),
            card(
                2,
                "한글 제목이 아주 길어서 열 너비를 넘는 카드입니다 정말로 깁니다",
                Some("결제"),
                State::Doing,
                &[("첫 조건", true), ("둘째 조건", false)],
            ),
            card(3, "완료된 카드", None, State::Done, &[("가", true)]),
        ];
        s.cards[1].node_id = Some(3);
        s.cards[1].workers = vec!["노드 3".into()];
        s.turns.insert(
            3,
            vec![Turn {
                id: 10,
                node_id: 3,
                started_at: "2026-12-13T01:02:03.000Z".into(),
                ended_at: Some("2026-12-13T01:02:09.000Z".into()),
                outcome: Some("completed".into()),
                is_error: Some(false),
                cost_usd: Some(0.0012),
                duration_ms: Some(6000),
            }],
        );
        s.ledger.push(ledger(
            1,
            3,
            Some(10),
            "completed",
            "첫 응답입니다. 한글 응답.",
        ));
        Arc::new(Fake {
            s: Mutex::new(s),
            gate_tx: Mutex::new(tx),
            gate_rx: Mutex::new(rx),
            interrupt_hold: Mutex::new(None),
            interrupt_fail: Mutex::new(None),
            interrupt_late: Mutex::new(None),
        })
    }

    fn release(&self, interrupted: bool) {
        self.gate_tx.lock().unwrap().send(interrupted).unwrap();
    }

    fn calls(&self) -> Vec<Request> {
        self.s.lock().unwrap().calls.clone()
    }
}

fn ledger(id: i64, node: i64, turn: Option<i64>, outcome: &str, text: &str) -> LedgerEntry {
    LedgerEntry {
        id,
        requested_at: "2026-12-13T01:02:03.000Z".into(),
        recorded_at: "2026-12-13T01:02:09.000Z".into(),
        request: "요청".into(),
        requester: "alice".into(),
        node_id: node,
        turn_id: turn,
        session_id: Some(format!("s-{node}")),
        request_type: None,
        duration_ms: Some(6000),
        wall_ms: 6500,
        usage: Some(Usage {
            input_tokens: 10,
            output_tokens: 20,
            cache_creation_input_tokens: 30,
            cache_read_input_tokens: 40,
        }),
        cost_usd: Some(0.0012),
        cost_session_usd: Some(0.0012),
        cost_guessed: false,
        cost_unread: false,
        files: Vec::new(),
        git_checked: false,
        outcome: outcome.into(),
        is_error: outcome != "completed",
        result_text: text.into(),
        run: Default::default(),
        card_actions: Vec::new(),
    }
}

fn changed(card: &Card, action: &str) -> Response {
    Response::CardChange {
        change: Box::new(Change {
            cards: vec![card.clone()],
            action: action.into(),
            commit: Some("abc1234".into()),
            commit_error: None,
            notices: Vec::new(),
        }),
    }
}

impl Api for Fake {
    fn call(&self, req: &Request) -> Result<Response, String> {
        if let Request::SessionSend {
            node_id, message, ..
        } = req
        {
            {
                let mut s = self.s.lock().unwrap();
                s.calls.push(req.clone());
                s.running.push(*node_id);
            }
            let interrupted = self
                .gate_rx
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(60))
                .unwrap_or(true);
            let mut s = self.s.lock().unwrap();
            s.running.retain(|n| n != node_id);
            let outcome = if interrupted {
                "aborted_streaming"
            } else {
                "completed"
            };
            let text = format!("답: {message}");
            let id = s.ledger.len() as i64 + 1;
            let turn = 100 + id;
            s.ledger
                .push(ledger(id, *node_id, Some(turn), outcome, &text));
            return Ok(Response::Turn {
                report: Box::new(TurnReport {
                    node_id: *node_id,
                    turn_id: turn,
                    session_id: format!("s-{node_id}"),
                    outcome: outcome.into(),
                    is_error: interrupted,
                    text,
                    cost_usd: Some(0.0005),
                    duration_ms: Some(10),
                    assistant_uuids: Vec::new(),
                    pid: 1,
                    notices: Vec::new(),
                    ledger_id: Some(id),
                }),
            });
        }
        let mut s = self.s.lock().unwrap();
        s.calls.push(req.clone());
        match req {
            Request::NodeList => Ok(Response::Nodes {
                nodes: s.nodes.clone(),
            }),
            Request::SessionRunning => Ok(Response::Running {
                node_ids: s.running.clone(),
            }),
            Request::CardList { .. } => Ok(Response::Cards {
                cards: s.cards.clone(),
                problems: Vec::new(),
                unrecorded: 0,
            }),
            Request::Report { .. } => Ok(Response::Report {
                report: Box::new(report::build(Inputs {
                    since: "2026-12-07".into(),
                    until: "2026-12-13".into(),
                    service: None,
                    cards: s.cards.clone(),
                    problems: Vec::new(),
                    worktrees: Vec::new(),
                    parents: HashMap::new(),
                    ledger: Vec::new(),
                })),
            }),
            Request::SessionShow { node_id } => {
                let node = s
                    .nodes
                    .iter()
                    .find(|n| n.id == *node_id)
                    .cloned()
                    .ok_or_else(|| format!("노드 {node_id}이 없습니다."))?;
                let turns = s.turns.get(node_id).cloned().unwrap_or_default();
                let messages = turns
                    .iter()
                    .map(|t| AssistantMessage {
                        uuid: format!("u{}", t.id),
                        turn_id: t.id,
                        preview: "미리보기 한글".into(),
                    })
                    .collect();
                Ok(Response::Session {
                    info: Box::new(SessionInfo {
                        running_pid: s.running.contains(node_id).then_some(4242),
                        node,
                        turns,
                        messages,
                    }),
                })
            }
            Request::LedgerList { node_id, .. } => {
                let entries: Vec<LedgerSummary> = s
                    .ledger
                    .iter()
                    .filter(|e| Some(e.node_id) == *node_id)
                    .map(|e| LedgerSummary {
                        id: e.id,
                        requested_at: e.requested_at.clone(),
                        requester: e.requester.clone(),
                        node_id: e.node_id,
                        request_type: None,
                        duration_ms: 1,
                        tokens: None,
                        cost_usd: None,
                        files: 0,
                        outcome: e.outcome.clone(),
                        is_error: e.is_error,
                        request_preview: String::new(),
                        cause: "person".into(),
                        auth: None,
                        model: None,
                        cost_guessed: false,
                    })
                    .collect();
                let total = entries.len() as i64;
                Ok(Response::Ledger {
                    entries: entries.into_iter().last().into_iter().collect(),
                    total,
                })
            }
            Request::LedgerShow { id } => s
                .ledger
                .iter()
                .find(|e| e.id == *id)
                .map(|e| Response::LedgerEntry {
                    entry: Box::new(e.clone()),
                })
                .ok_or_else(|| format!("작업 대장에 {id}번 줄이 없습니다.")),
            Request::CardNew {
                title,
                service,
                conditions,
                ..
            } => {
                let n = s.cards.iter().map(|c| c.number).max().unwrap_or(0) + 1;
                let conds: Vec<(&str, bool)> =
                    conditions.iter().map(|c| (c.as_str(), false)).collect();
                let c = card(n, title, service.as_deref(), State::Waiting, &conds);
                s.cards.push(c.clone());
                Ok(changed(&c, &format!("카드 {n:03}: 만들기")))
            }
            Request::CardMove {
                number,
                to,
                waiting,
                ..
            } => {
                let to = State::parse(to).ok_or_else(|| format!("알 수 없는 상태: {to}"))?;
                if to == State::Blocked && waiting.is_none() {
                    return Err("막힘으로 옮기려면 누구의 무엇을 기다리는지 적어야 합니다: --waiting <기다리는 것>".into());
                }
                let c = s
                    .cards
                    .iter_mut()
                    .find(|c| c.number == *number)
                    .ok_or("카드가 없습니다.")?;
                let from = c.state.unwrap();
                let w = waiting
                    .as_deref()
                    .map(|w| format!(" 기다림: {w}."))
                    .unwrap_or_default();
                c.log.push(format!("- 2026-12-13: 상태 {from} → {to}.{w}"));
                c.state = Some(to);
                c.state_text = to.as_str().into();
                let c = c.clone();
                Ok(changed(&c, &format!("카드 {number:03}: {from} → {to}")))
            }
            Request::CardCheck {
                number,
                index,
                undo,
                seen: None,
                by: None,
            } => {
                let c = s
                    .cards
                    .iter_mut()
                    .find(|c| c.number == *number)
                    .ok_or("카드가 없습니다.")?;
                c.conditions[index - 1].checked = !undo;
                let c = c.clone();
                Ok(changed(
                    &c,
                    &format!("카드 {number:03}: 완료 조건 {index} 체크"),
                ))
            }
            Request::CardSession { number, .. } => {
                let id = s.nodes.iter().map(|n| n.id).max().unwrap() + 1;
                let n = node(id, None, "card", &format!("카드 {number:03}"));
                s.nodes.push(n.clone());
                let c = s
                    .cards
                    .iter_mut()
                    .find(|c| c.number == *number)
                    .ok_or("카드가 없습니다.")?;
                c.node_id = Some(id);
                let c = c.clone();
                let Response::CardChange { change } = changed(&c, "세션 연결") else {
                    unreachable!()
                };
                Ok(Response::CardSession {
                    node: Box::new(n),
                    change,
                })
            }
            Request::SessionInterrupt { node_id } => {
                let running = s.running.contains(node_id);
                drop(s);
                let r = if !running {
                    Err(format!("노드 {node_id}에 진행 중인 턴이 없습니다."))
                } else if let Some(e) = self.interrupt_fail.lock().unwrap().clone() {
                    Err(e)
                } else {
                    if let Some(hold) = self.interrupt_hold.lock().unwrap().take() {
                        self.release(true);
                        let _ = hold.recv_timeout(Duration::from_secs(60));
                    }
                    Ok(Response::Ok)
                };
                if let Some(late) = self.interrupt_late.lock().unwrap().take() {
                    let _ = late.recv_timeout(Duration::from_secs(60));
                }
                r
            }
            Request::KnowledgeShow => Ok(Response::Knowledge {
                path: None,
                hr: None,
                stale: false,
            }),
            Request::KnowledgeConnect { path, .. } => Ok(Response::Knowledge {
                hr: None,
                stale: false,
                path: Some(path.clone()),
            }),
            Request::Hr { op } => {
                let text = match op {
                    HrOp::Status if s.hr_stale => {
                        "인력계획 낡음: company/profile.md가 바뀌었습니다."
                    }
                    HrOp::Status => "인력계획은 최신입니다.",
                    HrOp::Plan { .. } => {
                        s.hr_stale = false;
                        "HR팀장 인력계획: 신설 1건을 반영했습니다."
                    }
                    _ => return Err("사용법".into()),
                };
                Ok(Response::Knowledge {
                    path: None,
                    hr: Some(text.into()),
                    stale: s.hr_stale,
                })
            }
            other => Err(format!("가짜 API가 모르는 요청: {other:?}")),
        }
    }
}

// ---------------------------------------------------------------------------------------------

fn key(c: KeyCode) -> KeyEvent {
    KeyEvent::new(c, KeyModifiers::NONE)
}

fn press(app: &mut App, keys: &[KeyCode]) {
    for k in keys {
        app.on_key(key(*k));
    }
}

fn typ(app: &mut App, s: &str) {
    for c in s.chars() {
        app.on_key(key(KeyCode::Char(c)));
    }
}

fn keys_of(s: &str) -> Vec<KeyEvent> {
    s.chars()
        .map(|c| match c {
            '\n' => key(KeyCode::Enter),
            '\t' => key(KeyCode::Tab),
            c => key(KeyCode::Char(c)),
        })
        .collect()
}

fn idle(app: &mut App) {
    assert!(app.wait_idle(Duration::from_secs(10)), "요청이 끝나지 않음");
}

fn app_with(fake: &Arc<Fake>) -> App {
    let mut app = App::new(fake.clone(), TurnOptions::default());
    app.refresh_all();
    idle(&mut app);
    app
}

fn row(buf: &Buffer, y: u16) -> String {
    let mut s = String::new();
    let mut x = 0;
    while x < buf.area.width {
        let sym = buf[(x, y)].symbol();
        s.push_str(sym);
        x += width(sym).max(1) as u16;
    }
    s
}

fn render(app: &App, w: u16, h: u16) -> Vec<String> {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| view::draw(f, app)).unwrap();
    let buf = t.backend().buffer().clone();
    (0..h).map(|y| row(&buf, y)).collect()
}

fn col(s: &str, needle: &str) -> Option<usize> {
    s.find(needle).map(|i| width(&s[..i]))
}

// ---------------------------------------------------------------------------------------------

#[test]
fn 폭은_한글을_두_칸으로_세고_자를_때_반쪽을_남기지_않는다() {
    assert_eq!(width("가나abc"), 7);
    assert_eq!(fit("가나다라", 5), "가..");
    assert_eq!(width(&fit("가나다라마바사", 9)), 8);
    assert_eq!(fit("abc", 5), "abc");
    assert_eq!(fit("가나다", 3), "가");
    assert_eq!(pad("가", 4), "가  ");
    assert_eq!(width(&pad("한글 제목이 길다", 7)), 7);
    assert_eq!(fit("대기 → 진행·끝…\n", 30), "대기 -> 진행/끝... ");
    assert_eq!(wrap("가나다라", 5), ["가나", "다라"]);
    assert_eq!(wrap("가\n나", 10), ["가", "나"]);
    for w in 1..12 {
        for l in wrap("한글과 English가 섞인 줄입니다", w) {
            assert!(width(&l) <= w.max(2), "{w}: {l}");
        }
    }
}

#[test]
fn 입력_칸은_한글_커서를_두_칸으로_옮기고_넘치면_앞을_감춘다() {
    let mut i = Input::default();
    for c in "안녕 abc".chars() {
        i.insert(c);
    }
    assert_eq!(i.view(20), ("안녕 abc".to_string(), 8));
    i.home();
    i.right();
    assert_eq!(i.view(20).1, 2);
    i.end();
    i.backspace();
    assert_eq!(i.text(), "안녕 ab");
    i.set("가나다라마바사");
    let (t, cx) = i.view(6);
    assert!(width(&t) <= 6 && cx <= 5, "{t} {cx}");
    assert!(t.ends_with('사'), "{t}");
    i.insert('\n');
    assert_eq!(i.view(40).0, "가나다라마바사/");
}

#[test]
fn 트리_화면은_상태_종류_제목_폴더를_한글_폭에_맞춰_줄_세운다() {
    let fake = Fake::new();
    let app = app_with(&fake);
    assert_eq!(app.screen, Screen::Tree);
    let lines = render(&app, 100, 30);
    let all = lines.join("\n");
    assert!(lines[0].contains("1 트리"), "{all}");
    assert!(all.contains("노드 트리: 4개, 턴 진행 중 1개"), "{all}");
    let svc = lines.iter().find(|l| l.contains("결제 서비스")).unwrap();
    let wt = lines.iter().find(|l| l.contains("카드 002")).unwrap();
    let company = lines.iter().find(|l| l.contains("회사")).unwrap();
    assert_eq!(col(svc, "결제 서비스"), col(company, "회사").map(|c| c + 2));
    assert_eq!(col(wt, "카드 002"), col(svc, "결제 서비스"));
    assert!(svc.contains("진행 중"), "{svc}");
    assert!(wt.contains("worktree"), "{wt}");
    let abc = lines.iter().find(|l| l.contains("abc")).unwrap();
    assert!(abc.contains("세션 없음"), "{abc}");
    let rows: Vec<&String> = lines
        .iter()
        .filter(|l| {
            !l.contains("노드 1 company")
                && ["company", "service", "card", "request"]
                    .iter()
                    .any(|k| l.contains(&format!(" {k} ")))
        })
        .collect();
    assert_eq!(rows.len(), 4, "{all}");
    let folder_col = col(rows[0], "cwd").unwrap();
    for r in &rows {
        let c = col(r, "cwd")
            .or_else(|| col(r, "worktree"))
            .or_else(|| col(r, " - ").map(|c| c + 1));
        assert_eq!(c, Some(folder_col), "{r}");
        assert_eq!(width(r), 100, "{r}");
        assert!(r.ends_with('|'), "{r}");
    }
    let narrow = render(&app, 70, 30);
    let wt70 = narrow.iter().find(|l| l.contains("카드 002")).unwrap();
    assert!(
        wt70.contains("카드 002 한글 제목이 아주 ..") || wt70.contains(".."),
        "{wt70}"
    );
    assert_eq!(width(wt70), 70, "{wt70}");
    assert!(wt70.ends_with("worktree|"), "{wt70}");
    assert!(!all.contains('─') && !all.contains('│'), "{all}");
    assert!(all.contains("노드 1 company 회사"), "{all}");
}

#[test]
fn 보드는_상태별_열과_막힘의_기다림과_닫힌_카드_수를_보인다() {
    let fake = Fake::new();
    let mut app = app_with(&fake);
    press(&mut app, &[KeyCode::Char('2')]);
    idle(&mut app);
    let lines = render(&app, 120, 34);
    let all = lines.join("\n");
    for h in ["대기 1", "진행 1", "검토 0", "막힘 0"] {
        assert!(all.contains(h), "{h}\n{all}");
    }
    assert!(
        all.contains("닫힌 카드: 완료 1, 취소 0, 종료 0 (z: 펼치기)"),
        "{all}"
    );
    let card2 = lines.iter().find(|l| l.contains("002 ")).unwrap();
    assert!(card2.contains(".."), "{card2}");
    let bars = |l: &str| -> Vec<usize> {
        let mut out = Vec::new();
        let mut x = 0;
        for c in l.chars() {
            if c == '|' {
                out.push(x);
            }
            x += super::text::char_width(c);
        }
        out
    };
    let head = lines.iter().position(|l| l.contains("대기 1")).unwrap();
    let want = bars(&lines[head + 1]);
    assert_eq!(want.len(), 8, "{}", lines[head + 1]);
    assert_eq!(bars(card2), want, "{card2}");
    assert!(all.contains("카드 001 대기 카드"), "{all}");

    press(&mut app, &[KeyCode::Char('m')]);
    let Some(Dialog::MoveChoose { sel, .. }) = &app.dialog else {
        panic!("옮기기 창이 없다");
    };
    assert_eq!(*sel, 1);
    press(&mut app, &[KeyCode::Down, KeyCode::Down, KeyCode::Enter]);
    let Some(Dialog::MoveFields { to, fields, .. }) = &app.dialog else {
        panic!("칸 창이 없다");
    };
    assert_eq!(*to, State::Blocked);
    assert_eq!(fields.len(), 3);
    let shown = render(&app, 120, 34).join("\n");
    assert!(shown.contains("기다리는 것 --waiting (필요"), "{shown}");
    press(&mut app, &[KeyCode::Enter, KeyCode::Enter, KeyCode::Enter]);
    idle(&mut app);
    assert!(app.status.error);
    assert_eq!(
        app.status.text,
        "막힘으로 옮기려면 누구의 무엇을 기다리는지 적어야 합니다: --waiting <기다리는 것>"
    );
    let shown = render(&app, 120, 34).join("\n");
    assert!(shown.contains("막힘으로 옮기려면 누구의 무엇을"), "{shown}");

    press(
        &mut app,
        &[
            KeyCode::Char('m'),
            KeyCode::Down,
            KeyCode::Down,
            KeyCode::Enter,
        ],
    );
    typ(&mut app, "대표의 계약서. 사유: 같은 글");
    press(&mut app, &[KeyCode::Enter, KeyCode::Enter, KeyCode::Enter]);
    idle(&mut app);
    assert!(!app.status.error, "{:?}", app.status);
    assert_eq!(app.status.text, "카드 001: 대기 → 막힘 (커밋 abc1234)");
    assert_eq!(app.board_col, 3);
    let lines = render(&app, 120, 34);
    let all = lines.join("\n");
    assert!(all.contains("막힘 1"), "{all}");
    assert!(
        all.contains("기다림: 대표의 계약서. 사유: 같은 글"),
        "{all}"
    );
    assert!(
        all.contains("카드 001: 대기 -> 막힘 (커밋 abc1234)"),
        "{all}"
    );
    let req = fake
        .calls()
        .into_iter()
        .rev()
        .find(|r| matches!(r, Request::CardMove { .. }))
        .unwrap();
    assert_eq!(
        req,
        Request::CardMove {
            number: 1,
            to: "막힘".into(),
            by: None,
            reason: None,
            waiting: Some("대표의 계약서. 사유: 같은 글".into()),
        }
    );

    press(&mut app, &[KeyCode::Char('z')]);
    let all = render(&app, 120, 34).join("\n");
    assert!(
        all.contains("닫힘 1") && all.contains("003 [완료] 완료된 카드"),
        "{all}"
    );
}

#[test]
fn 키로_카드를_만들고_조건을_체크하고_세션을_연다() {
    let fake = Fake::new();
    let mut app = app_with(&fake);
    press(&mut app, &[KeyCode::Char('2')]);
    idle(&mut app);
    press(&mut app, &[KeyCode::Char('n')]);
    typ(&mut app, "환불이 두 번 됨");
    press(&mut app, &[KeyCode::Enter]);
    typ(&mut app, "결제");
    press(&mut app, &[KeyCode::Enter]);
    typ(&mut app, "환불 한 번만");
    press(&mut app, &[KeyCode::Enter]);
    typ(&mut app, "시험 통과");
    press(&mut app, &[KeyCode::Enter]);
    let shown = render(&app, 100, 30).join("\n");
    assert!(shown.contains("더한 완료 조건 2개"), "{shown}");
    assert!(shown.contains("2. 시험 통과"), "{shown}");
    press(&mut app, &[KeyCode::Enter]);
    idle(&mut app);
    assert!(app.dialog.is_none());
    assert_eq!(app.status.text, "카드 004: 만들기 (커밋 abc1234)");
    assert!(fake.calls().contains(&Request::CardNew {
        title: "환불이 두 번 됨".into(),
        service: Some("결제".into()),
        feature: None,
        role: None,
        conditions: vec!["환불 한 번만".into(), "시험 통과".into()],
        body: None,
        requester: None,
    }));
    assert_eq!(app.selected_card().unwrap().number, 4);

    press(
        &mut app,
        &[KeyCode::Char('c'), KeyCode::Down, KeyCode::Char(' ')],
    );
    idle(&mut app);
    assert!(fake.calls().contains(&Request::CardCheck {
        number: 4,
        index: 2,
        undo: false,
        seen: None,
        by: None,
    }));
    assert!(app.selected_card().unwrap().conditions[1].checked);
    press(
        &mut app,
        &[KeyCode::Char('c'), KeyCode::Down, KeyCode::Enter],
    );
    idle(&mut app);
    assert!(fake.calls().contains(&Request::CardCheck {
        number: 4,
        index: 2,
        undo: true,
        seen: None,
        by: None,
    }));

    press(&mut app, &[KeyCode::Char('s')]);
    idle(&mut app);
    assert_eq!(app.screen, Screen::Session);
    assert_eq!(app.session_node, Some(5));
    assert!(
        app.status.text.starts_with("카드 세션: 노드 5"),
        "{:?}",
        app.status
    );
    press(
        &mut app,
        &[KeyCode::Char('2'), KeyCode::Char('n'), KeyCode::Esc],
    );
    assert!(app.dialog.is_none());
}

#[test]
fn 세션_화면에서_보내고_진행_중을_보이고_중단하면_대장_줄이_나온다() {
    let fake = Fake::new();
    let mut app = app_with(&fake);
    press(&mut app, &[KeyCode::Down, KeyCode::Down, KeyCode::Enter]);
    idle(&mut app);
    assert_eq!(app.screen, Screen::Session);
    assert_eq!(app.session_node, Some(3));
    let lines = render(&app, 100, 30);
    let all = lines.join("\n");
    assert!(all.contains("상태: 쉬는 중 (프로세스 없음)"), "{all}");
    let shown = dendra_core::clock::local_short("2026-12-13T01:02:03.000Z");
    assert!(!shown.contains('T') && !shown.ends_with("UTC"), "{shown}");
    assert!(
        all.contains(&format!("턴 10 {shown} completed $0.0012  미리보기 한글")),
        "{all}"
    );
    assert!(
        all.contains("(시각은 이 PC 기준)") && !all.contains("UTC"),
        "{all}"
    );
    assert_eq!(
        app.session.as_ref().unwrap().info.turns[0].started_at,
        "2026-12-13T01:02:03.000Z"
    );
    assert!(all.contains("첫 응답입니다. 한글 응답."), "{all}");
    assert!(
        all.contains("대장 1: completed, 6.0초, 토큰 100, $0.0012, 파일 0개, 요청자 alice"),
        "{all}"
    );
    assert!(
        all.contains("작업 폴더(worktree) C:\\데이터 폴더\\worktrees\\결제\\002"),
        "{all}"
    );

    press(&mut app, &[KeyCode::Char('i')]);
    assert!(app.typing);
    app.on_keys(&keys_of("안녕\n하세요"), std::time::Instant::now());
    assert_eq!(app.message.text(), "안녕\n하세요");
    let mut t = Terminal::new(TestBackend::new(100, 30)).unwrap();
    t.draw(|f| view::draw(f, &app)).unwrap();
    t.backend_mut().assert_cursor_position((1 + 11, 26));

    press(&mut app, &[KeyCode::Enter]);
    assert!(matches!(app.dialog, Some(Dialog::ConfirmPasteSend)));
    press(&mut app, &[KeyCode::Char('y')]);
    assert!(!app.typing);
    assert!(app.sending.contains_key(&3));
    std::thread::sleep(Duration::from_millis(100));
    app.refresh_session();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while app
        .session
        .as_ref()
        .is_none_or(|s| s.info.running_pid.is_none())
    {
        app.drain();
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
        app.refresh_session();
    }
    let all = render(&app, 100, 30).join("\n");
    assert!(all.contains("상태: 턴 진행 중 (pid 4242)"), "{all}");
    assert!(all.contains("보낸 턴 진행 중: 노드 3"), "{all}");
    press(&mut app, &[KeyCode::Char('i')]);
    typ(&mut app, "또");
    press(&mut app, &[KeyCode::Enter]);
    assert!(app.status.error && app.status.text.contains("아직 진행 중"));
    press(&mut app, &[KeyCode::Esc]);

    press(&mut app, &[KeyCode::Char('q')]);
    assert!(matches!(app.dialog, Some(Dialog::ConfirmQuit)));
    let all = render(&app, 100, 30).join("\n");
    assert!(all.contains("데몬이 턴을 중단합니다"), "{all}");
    press(&mut app, &[KeyCode::Char('n')]);
    assert!(!app.quit && app.dialog.is_none());

    press(&mut app, &[KeyCode::Char('x')]);
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !app.status.text.contains("중단 요청을 보냈습니다") {
        assert!(std::time::Instant::now() < deadline, "{:?}", app.status);
        app.drain();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(app.sending.contains_key(&3));
    fake.release(true);
    idle(&mut app);
    assert!(app.sending.is_empty());
    assert!(app.status.error, "{:?}", app.status);
    assert!(
        app.status.text.contains("aborted_streaming"),
        "{:?}",
        app.status
    );
    let all = render(&app, 100, 30).join("\n");
    assert!(all.contains("대장 2: aborted_streaming(오류)"), "{all}");
    assert!(
        all.contains("답: 안녕/하세요") || all.contains("답: 안녕"),
        "{all}"
    );
    let sent = fake
        .calls()
        .into_iter()
        .find(|r| matches!(r, Request::SessionSend { .. }))
        .unwrap();
    assert_eq!(
        sent,
        Request::SessionSend {
            node_id: 3,
            message: "안녕\n하세요".into(),
            options: TurnOptions::default()
        }
    );
    press(&mut app, &[KeyCode::Char('q')]);
    assert!(app.quit);
}

#[test]
fn 중단_답보다_턴_끝이_먼저_와도_끝난_턴의_상태가_남는다() {
    let fake = Fake::new();
    let (hold_tx, hold_rx) = channel::<()>();
    *fake.interrupt_hold.lock().unwrap() = Some(hold_rx);
    let mut app = app_with(&fake);
    press(&mut app, &[KeyCode::Down, KeyCode::Down, KeyCode::Enter]);
    idle(&mut app);
    assert_eq!(app.session_node, Some(3));
    press(&mut app, &[KeyCode::Char('i')]);
    typ(&mut app, "안녕");
    press(&mut app, &[KeyCode::Enter]);
    assert!(app.sending.contains_key(&3));
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !fake.s.lock().unwrap().running.contains(&3) {
        assert!(std::time::Instant::now() < deadline, "턴이 시작되지 않았다");
        app.drain();
        std::thread::sleep(Duration::from_millis(5));
    }
    press(&mut app, &[KeyCode::Char('x')]);
    while app.sending.contains_key(&3) {
        assert!(std::time::Instant::now() < deadline, "{:?}", app.status);
        app.drain();
        std::thread::sleep(Duration::from_millis(5));
    }
    let ended = app.status.clone();
    assert!(
        ended.error && ended.text.contains("aborted_streaming"),
        "{ended:?}"
    );
    hold_tx.send(()).unwrap();
    idle(&mut app);
    assert!(
        fake.calls()
            .iter()
            .any(|r| matches!(r, Request::SessionInterrupt { node_id: 3 })),
        "중단 요청이 가지 않았다"
    );
    assert_eq!(app.status, ended);
    let all = render(&app, 100, 30).join("\n");
    assert!(!all.contains("중단 요청을 보냈습니다"), "{all}");
    assert!(all.contains("대장 2: aborted_streaming(오류)"), "{all}");
}

#[test]
fn 다른_곳에서_띄운_턴의_중단_답은_성공도_실패도_보인다() {
    let fake = Fake::new();
    fake.s.lock().unwrap().running.push(3);
    let mut app = app_with(&fake);
    press(&mut app, &[KeyCode::Down, KeyCode::Down, KeyCode::Enter]);
    idle(&mut app);
    assert_eq!(app.session_node, Some(3));
    assert!(app.is_running(3) && app.sending.is_empty());

    press(&mut app, &[KeyCode::Char('x')]);
    assert!(app.status.text.contains("보내는 중"), "{:?}", app.status);
    idle(&mut app);
    assert!(
        !app.status.error && app.status.text.contains("노드 3에 중단 요청을 보냈습니다"),
        "{:?}",
        app.status
    );

    *fake.interrupt_fail.lock().unwrap() = Some("중단 요청을 보낼 수 없습니다: 가짜 실패".into());
    press(&mut app, &[KeyCode::Char('x')]);
    idle(&mut app);
    assert!(
        app.status.error && app.status.text.contains("가짜 실패"),
        "{:?}",
        app.status
    );
    assert!(app.sending.is_empty());
    let interrupts = fake
        .calls()
        .iter()
        .filter(|r| matches!(r, Request::SessionInterrupt { node_id: 3 }))
        .count();
    assert_eq!(interrupts, 2);
}

fn drain_until(app: &mut App, what: &str, mut done: impl FnMut(&App) -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !done(app) {
        assert!(
            std::time::Instant::now() < deadline,
            "{what}: {:?}",
            app.status
        );
        app.drain();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn session_app(fake: &Arc<Fake>) -> App {
    let mut app = app_with(fake);
    press(&mut app, &[KeyCode::Down, KeyCode::Down, KeyCode::Enter]);
    idle(&mut app);
    assert_eq!(app.session_node, Some(3));
    app
}

fn send_turn(fake: &Arc<Fake>, app: &mut App, text: &str) -> Status {
    press(app, &[KeyCode::Char('i')]);
    typ(app, text);
    press(app, &[KeyCode::Enter]);
    assert!(app.sending.contains_key(&3), "{:?}", app.status);
    let sent = app.status.clone();
    assert!(
        !sent.error && sent.text.contains("노드 3에 보냈습니다"),
        "{sent:?}"
    );
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !fake.s.lock().unwrap().running.contains(&3) {
        assert!(std::time::Instant::now() < deadline, "턴이 시작되지 않았다");
        std::thread::sleep(Duration::from_millis(5));
    }
    sent
}

#[test]
fn 앞_턴의_늦은_중단_성공_답은_새_턴의_상태를_덮지_않는다() {
    let fake = Fake::new();
    let mut app = session_app(&fake);
    send_turn(&fake, &mut app, "하나");
    let (late_tx, late_rx) = channel::<()>();
    *fake.interrupt_late.lock().unwrap() = Some(late_rx);
    press(&mut app, &[KeyCode::Char('x')]);
    assert!(app.interrupting(3));
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !fake
        .calls()
        .iter()
        .any(|r| matches!(r, Request::SessionInterrupt { node_id: 3 }))
    {
        assert!(
            std::time::Instant::now() < deadline,
            "중단 요청이 가지 않았다"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    fake.release(true);
    drain_until(&mut app, "턴 1 끝", |a| !a.sending.contains_key(&3));
    assert!(
        app.status.error && app.status.text.contains("aborted_streaming"),
        "{:?}",
        app.status
    );
    assert!(app.interrupting(3));
    let sent = send_turn(&fake, &mut app, "둘");
    late_tx.send(()).unwrap();
    drain_until(&mut app, "중단 답", |a| !a.interrupting(3));
    assert_eq!(app.status, sent);
    assert!(app.sending.contains_key(&3));
    let all = render(&app, 100, 30).join("\n");
    assert!(!all.contains("중단 요청을 보냈습니다"), "{all}");
    fake.release(false);
    idle(&mut app);
    assert!(app.sending.is_empty());
    assert!(
        !app.status.error && app.status.text.contains("completed"),
        "{:?}",
        app.status
    );
}

#[test]
fn 앞_턴의_늦은_중단_실패_답은_새_턴의_상태를_덮지_않는다() {
    let fake = Fake::new();
    let mut app = session_app(&fake);
    send_turn(&fake, &mut app, "하나");
    fake.release(false);
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while fake.s.lock().unwrap().running.contains(&3) {
        assert!(std::time::Instant::now() < deadline, "턴 1이 끝나지 않았다");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(app.sending.contains_key(&3));
    let (late_tx, late_rx) = channel::<()>();
    *fake.interrupt_late.lock().unwrap() = Some(late_rx);
    press(&mut app, &[KeyCode::Char('x')]);
    assert!(app.interrupting(3));
    drain_until(&mut app, "턴 1 끝", |a| !a.sending.contains_key(&3));
    assert!(
        !app.status.error && app.status.text.contains("completed"),
        "{:?}",
        app.status
    );
    assert!(app.interrupting(3));
    let sent = send_turn(&fake, &mut app, "둘");
    late_tx.send(()).unwrap();
    drain_until(&mut app, "중단 답", |a| !a.interrupting(3));
    assert_eq!(app.status, sent);
    assert!(app.sending.contains_key(&3));
    fake.release(false);
    idle(&mut app);
    assert!(app.sending.is_empty());
    let interrupts = fake
        .calls()
        .iter()
        .filter(|r| matches!(r, Request::SessionInterrupt { node_id: 3 }))
        .count();
    assert_eq!(interrupts, 1);
}

#[test]
fn 중단_요청이_도는_중에_x를_다시_눌러도_상태를_바꾸지_않는다() {
    let fake = Fake::new();
    let mut app = session_app(&fake);
    send_turn(&fake, &mut app, "하나");
    let (late_tx, late_rx) = channel::<()>();
    *fake.interrupt_late.lock().unwrap() = Some(late_rx);
    press(&mut app, &[KeyCode::Char('x')]);
    assert!(app.interrupting(3));
    assert!(app.status.text.contains("보내는 중"), "{:?}", app.status);
    fake.release(true);
    drain_until(&mut app, "턴 끝", |a| !a.sending.contains_key(&3));
    let ended = app.status.clone();
    assert!(
        ended.error && ended.text.contains("aborted_streaming"),
        "{ended:?}"
    );
    app.session.as_mut().unwrap().info.running_pid = Some(4242);
    press(&mut app, &[KeyCode::Char('x')]);
    assert_eq!(app.status, ended);
    late_tx.send(()).unwrap();
    idle(&mut app);
    assert_eq!(app.status, ended);
    let interrupts = fake
        .calls()
        .iter()
        .filter(|r| matches!(r, Request::SessionInterrupt { node_id: 3 }))
        .count();
    assert_eq!(interrupts, 1);
}

#[test]
fn 모델을_부르는_요청은_보낼_때만_간다() {
    let fake = Fake::new();
    let mut app = app_with(&fake);
    for k in ['1', '2', '3', '4', 'r', '2', 'z', 'r', '3', 'r', '1'] {
        press(&mut app, &[KeyCode::Char(k)]);
        idle(&mut app);
        app.tick(std::time::Instant::now() + Duration::from_secs(60));
        idle(&mut app);
    }
    assert!(
        !fake
            .calls()
            .iter()
            .any(|r| matches!(r, Request::SessionSend { .. })),
        "{:?}",
        fake.calls()
    );
}

#[test]
fn 인력계획이_낡았으면_화면을_열_때_알리고_h와_y를_고를_때만_다시_계획한다() {
    let fake = Fake::new();
    fake.s.lock().unwrap().hr_stale = true;
    let mut app = app_with(&fake);
    let plans = |f: &Fake| {
        f.calls()
            .iter()
            .filter(|r| {
                matches!(
                    r,
                    Request::Hr {
                        op: HrOp::Plan { .. }
                    }
                )
            })
            .count()
    };
    assert!(
        fake.calls()
            .iter()
            .any(|r| matches!(r, Request::Hr { op: HrOp::Status }))
    );
    assert!(app.hr_stale);
    let shown = render(&app, 100, 30).join("\n");
    assert!(shown.contains("인력계획 낡음(H)"), "{shown}");
    assert!(
        shown.contains("company/profile.md가 바뀌었습니다. H: 다시 계획"),
        "{shown}"
    );
    for k in ['1', '2', '3', '4', 'r', '1'] {
        press(&mut app, &[KeyCode::Char(k)]);
        idle(&mut app);
    }
    press(&mut app, &[KeyCode::Char('H')]);
    assert!(matches!(app.dialog, Some(Dialog::ConfirmHr)));
    let shown = render(&app, 100, 30).join("\n");
    assert!(shown.contains("모델을 부릅니다"), "{shown}");
    press(&mut app, &[KeyCode::Char('n')]);
    idle(&mut app);
    assert!(app.dialog.is_none());
    press(&mut app, &[KeyCode::Char('H'), KeyCode::Esc]);
    idle(&mut app);
    assert_eq!(plans(&fake), 0);
    press(&mut app, &[KeyCode::Char('H'), KeyCode::Char('ㅛ')]);
    idle(&mut app);
    assert_eq!(plans(&fake), 1);
    assert!(!app.hr_stale && !app.hr_planning);
    let shown = render(&app, 100, 30).join("\n");
    assert!(!shown.contains("인력계획 낡음"), "{shown}");
    assert!(shown.contains("신설 1건을 반영했습니다"), "{shown}");
    let fresh = Fake::new();
    let app = app_with(&fresh);
    assert!(!app.hr_stale);
    assert!(!render(&app, 100, 30).join("\n").contains("인력계획"));
}

#[test]
fn 상태_요청이_도는_중에_h와_y를_누르면_그렇다고_알린다() {
    let fake = Fake::new();
    fake.s.lock().unwrap().hr_stale = true;
    let mut app = App::new(fake.clone(), TurnOptions::default());
    app.refresh_all();
    press(&mut app, &[KeyCode::Char('H'), KeyCode::Char('y')]);
    assert!(app.status.error, "{}", app.status.text);
    assert!(
        app.status.text.contains("아직 진행 중"),
        "{}",
        app.status.text
    );
    assert!(!app.hr_planning);
    idle(&mut app);
    assert!(!fake.calls().iter().any(|r| matches!(
        r,
        Request::Hr {
            op: HrOp::Plan { .. }
        }
    )));
}

#[test]
fn 보고_화면은_보고_글을_보이고_퍼센트가_없다() {
    let fake = Fake::new();
    let mut app = app_with(&fake);
    press(&mut app, &[KeyCode::Char('4')]);
    idle(&mut app);
    let all = render(&app, 100, 40).join("\n");
    assert!(all.contains("1. 사람의 결정이 필요한 것"), "{all}");
    assert!(all.contains("- 완료 조건을 모두 통과한 카드"), "{all}");
    assert!(!all.contains('%'), "{all}");
    press(&mut app, &[KeyCode::PageDown]);
    let after = render(&app, 100, 40).join("\n");
    assert_ne!(all, after);
}

#[test]
fn 어떤_크기로_그려도_넘치거나_멈추지_않는다() {
    let fake = Fake::new();
    let mut app = app_with(&fake);
    for screen in ['1', '2', '3', '4'] {
        press(&mut app, &[KeyCode::Char(screen)]);
        idle(&mut app);
        for (w, h) in [
            (1, 1),
            (20, 5),
            (49, 13),
            (50, 14),
            (61, 17),
            (80, 24),
            (133, 41),
            (240, 70),
        ] {
            let lines = render(&app, w, h);
            for l in &lines {
                assert!(width(l) <= w as usize, "{w}x{h}: {l}");
            }
            if (10..view::MIN_WIDTH).contains(&w) {
                assert!(lines.join("").contains("창이 너무"), "{w}x{h}");
            }
        }
    }
    press(&mut app, &[KeyCode::Char('2'), KeyCode::Char('n')]);
    for (w, h) in [(50, 14), (80, 24)] {
        render(&app, w, h);
    }
}

// ---------------------------------------------------------------------------------------------
//

#[derive(Clone, Default)]
struct Wire(std::rc::Rc<std::cell::RefCell<Vec<u8>>>);

impl std::io::Write for Wire {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Wire {
    fn take(&self) -> Vec<u8> {
        std::mem::take(&mut *self.0.borrow_mut())
    }
}

type Grid = Vec<Vec<Option<String>>>;

struct Vt {
    w: usize,
    h: usize,
    grid: Grid,
    cx: usize,
    cy: usize,
    wrap: bool,
    scrolled: usize,
}

fn blank_row(w: usize) -> Vec<Option<String>> {
    vec![Some(" ".into()); w]
}

impl Vt {
    fn new(w: u16, h: u16) -> Vt {
        let (w, h) = (w as usize, h as usize);
        Vt {
            w,
            h,
            grid: vec![blank_row(w); h],
            cx: 0,
            cy: 0,
            wrap: false,
            scrolled: 0,
        }
    }

    fn resize(&mut self, w: u16, h: u16) {
        let (w, h) = (w as usize, h as usize);
        self.grid.resize(h, blank_row(w));
        for r in &mut self.grid {
            r.resize(w, Some(" ".into()));
            if r.last()
                .is_some_and(|c| c.as_deref().is_some_and(|c| width(c) == 2))
            {
                *r.last_mut().unwrap() = Some(" ".into());
            }
        }
        self.w = w;
        self.h = h;
        self.cx = self.cx.min(w - 1);
        self.cy = self.cy.min(h - 1);
        self.wrap = false;
    }

    fn rows(&self) -> Vec<String> {
        self.grid
            .iter()
            .map(|r| r.iter().flatten().map(String::as_str).collect())
            .collect()
    }

    fn newline(&mut self) {
        self.cx = 0;
        if self.cy + 1 == self.h {
            self.grid.remove(0);
            self.grid.push(blank_row(self.w));
            self.scrolled += 1;
        } else {
            self.cy += 1;
        }
    }

    fn feed(&mut self, bytes: &[u8]) {
        let s = String::from_utf8(bytes.to_vec()).expect("UTF-8 출력");
        let mut it = s.chars().peekable();
        while let Some(c) = it.next() {
            if c == '\x1b' {
                assert_eq!(it.next(), Some('['), "CSI만 쓴다");
                let mut params = String::new();
                let fin = loop {
                    let d = it.next().expect("CSI 끝");
                    if d.is_ascii_alphabetic() {
                        break d;
                    }
                    params.push(d);
                };
                match (fin, params.as_str()) {
                    ('H', p) => {
                        let mut n = p.split(';').map(|v| v.parse::<usize>().unwrap_or(1));
                        self.cy = (n.next().unwrap_or(1) - 1).min(self.h - 1);
                        self.cx = (n.next().unwrap_or(1) - 1).min(self.w - 1);
                        self.wrap = false;
                    }
                    ('K', "2") => self.grid[self.cy] = blank_row(self.w),
                    ('J', "2") => self.grid = vec![blank_row(self.w); self.h],
                    _ => {}
                }
                continue;
            }
            let cw = width(&c.to_string()).max(1);
            if self.wrap || self.cx + cw > self.w {
                self.newline();
                self.wrap = false;
            }
            let (x, row) = (self.cx, &mut self.grid[self.cy]);
            let blank_other_half = |row: &mut Vec<Option<String>>, x: usize| {
                if row[x].is_none() && x > 0 {
                    row[x - 1] = Some(" ".into());
                }
                if row[x].as_deref().is_some_and(|c| width(c) == 2) && x + 1 < row.len() {
                    row[x + 1] = Some(" ".into());
                }
            };
            blank_other_half(row, x);
            if cw == 2 {
                blank_other_half(row, x + 1);
            }
            row[x] = Some(c.to_string());
            if cw == 2 {
                row[x + 1] = None;
            }
            if x + cw == self.w {
                self.cx = self.w - 1;
                self.wrap = true;
            } else {
                self.cx = x + cw;
            }
        }
    }
}

struct Resizable {
    inner: ratatui::backend::CrosstermBackend<Wire>,
    sizes: std::rc::Rc<std::cell::RefCell<std::collections::VecDeque<ratatui::layout::Size>>>,
}

impl ratatui::backend::Backend for Resizable {
    type Error = std::io::Error;
    fn draw<'a, I>(&mut self, content: I) -> std::io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a ratatui::buffer::Cell)>,
    {
        self.inner.draw(content)
    }
    fn hide_cursor(&mut self) -> std::io::Result<()> {
        self.inner.hide_cursor()
    }
    fn show_cursor(&mut self) -> std::io::Result<()> {
        self.inner.show_cursor()
    }
    fn get_cursor_position(&mut self) -> std::io::Result<ratatui::layout::Position> {
        Ok(ratatui::layout::Position::ORIGIN)
    }
    fn set_cursor_position<P: Into<ratatui::layout::Position>>(
        &mut self,
        p: P,
    ) -> std::io::Result<()> {
        self.inner.set_cursor_position(p)
    }
    fn clear(&mut self) -> std::io::Result<()> {
        self.inner.clear()
    }
    fn clear_region(&mut self, t: ratatui::backend::ClearType) -> std::io::Result<()> {
        self.inner.clear_region(t)
    }
    fn size(&self) -> std::io::Result<ratatui::layout::Size> {
        let mut q = self.sizes.borrow_mut();
        Ok(if q.len() > 1 {
            q.pop_front().unwrap()
        } else {
            q[0]
        })
    }
    fn window_size(&mut self) -> std::io::Result<ratatui::backend::WindowSize> {
        Ok(ratatui::backend::WindowSize {
            columns_rows: self.size()?,
            pixels: ratatui::layout::Size::default(),
        })
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

type ModelTerm = Terminal<super::backend::RowBackend<Resizable, Wire>>;

struct Model {
    wire: Wire,
    vt: Vt,
    term: ModelTerm,
    sizes: std::rc::Rc<std::cell::RefCell<std::collections::VecDeque<ratatui::layout::Size>>>,
}

impl Model {
    fn new(w: u16, h: u16) -> Model {
        let wire = Wire::default();
        let sizes = std::rc::Rc::new(std::cell::RefCell::new(
            [ratatui::layout::Size::new(w, h)].into(),
        ));
        let back = super::backend::RowBackend::new(
            Resizable {
                inner: ratatui::backend::CrosstermBackend::new(wire.clone()),
                sizes: sizes.clone(),
            },
            wire.clone(),
        );
        Model {
            wire,
            vt: Vt::new(w, h),
            term: Terminal::new(back).unwrap(),
            sizes,
        }
    }

    fn resize(&mut self, w: u16, h: u16) {
        *self.sizes.borrow_mut() = [ratatui::layout::Size::new(w, h)].into();
        self.vt.resize(w, h);
    }

    fn resize_mid_draw(&mut self, w: u16, h: u16) {
        let old = *self.sizes.borrow().back().unwrap();
        *self.sizes.borrow_mut() = [old, ratatui::layout::Size::new(w, h)].into();
        self.vt.resize(w, h);
    }

    fn draw(&mut self, app: &App) -> Result<(), String> {
        let frame = self.term.draw(|f| view::draw(f, app)).unwrap();
        let want: Vec<String> = (0..frame.area.height)
            .map(|y| row(frame.buffer, y))
            .collect();
        let bytes = self.wire.take();
        self.vt.feed(&bytes);
        let got = self.vt.rows();
        if self.vt.scrolled > 0 {
            return Err(format!(
                "화면이 {}줄 올라갔다\n{}",
                self.vt.scrolled,
                got.join("\n")
            ));
        }
        if got.len() != want.len() {
            return Err(format!("줄 수 {} != {}", got.len(), want.len()));
        }
        for y in 0..got.len() {
            if got[y] != want[y] {
                return Err(format!(
                    "{y}번째 줄\n모형: {:?}\n버퍼: {:?}\n{}",
                    got[y],
                    want[y],
                    got.join("\n")
                ));
            }
        }
        Ok(())
    }
}

fn board_app() -> (Arc<Fake>, App) {
    let fake = Fake::new();
    let mut app = app_with(&fake);
    press(&mut app, &[KeyCode::Char('2')]);
    idle(&mut app);
    (fake, app)
}

#[test]
fn 실제_출력은_대화_상자를_닫고_화면을_바꿔도_한글_조각을_남기지_않는다() {
    let mut m = Model::new(100, 30);
    let fake = Fake::new();
    let mut app = app_with(&fake);
    let check = |m: &mut Model, app: &App, what: &str| {
        if let Err(e) = m.draw(app) {
            panic!("{what}: {e}");
        }
    };
    check(&mut m, &app, "트리");
    press(&mut app, &[KeyCode::Char('2')]);
    idle(&mut app);
    check(&mut m, &app, "보드");
    press(&mut app, &[KeyCode::Char('n')]);
    check(&mut m, &app, "새 카드 상자");
    typ(&mut app, "한글 입력 시험 카드");
    press(&mut app, &[KeyCode::Enter]);
    typ(&mut app, "결제");
    press(&mut app, &[KeyCode::Enter]);
    typ(&mut app, "화면에서 만든 조건");
    check(&mut m, &app, "조건 입력");
    press(&mut app, &[KeyCode::Enter]);
    check(&mut m, &app, "조건 더함");
    press(&mut app, &[KeyCode::Enter]);
    check(&mut m, &app, "만드는 중");
    idle(&mut app);
    check(&mut m, &app, "만든 뒤");
    press(&mut app, &[KeyCode::Char('m')]);
    check(&mut m, &app, "옮기기 상자");
    press(&mut app, &[KeyCode::Esc, KeyCode::Char('1')]);
    check(&mut m, &app, "트리로");
    press(&mut app, &[KeyCode::Char('4')]);
    check(&mut m, &app, "보고");
    press(&mut app, &[KeyCode::Char('2')]);
    check(&mut m, &app, "다시 보드");
}

#[test]
fn 창을_줄이면_새_넓이로만_다시_쓴다() {
    let (_fake, mut app) = board_app();
    let mut m = Model::new(100, 30);
    m.draw(&app).unwrap();
    m.resize(80, 30);
    m.draw(&app).expect("줄인 뒤 첫 그림");
    press(&mut app, &[KeyCode::Right, KeyCode::Char('n')]);
    m.draw(&app).expect("상자");
    press(&mut app, &[KeyCode::Esc]);
    m.draw(&app).expect("상자 닫음");
    m.resize(70, 20);
    m.draw(&app).expect("높이도 줄임");
}

#[test]
fn 창을_넓히면_새_넓이의_빈_그림자에서_다시_그린다() {
    let (_fake, mut app) = board_app();
    let mut m = Model::new(80, 24);
    m.draw(&app).unwrap();
    m.resize(100, 30);
    m.draw(&app).expect("넓힌 뒤 첫 그림");
    press(&mut app, &[KeyCode::Char('1')]);
    idle(&mut app);
    m.draw(&app).expect("트리로");
    press(&mut app, &[KeyCode::Char('2')]);
    idle(&mut app);
    m.draw(&app).expect("다시 보드");
}

#[test]
fn 그리는_도중에_창을_줄여도_넘치지_않고_다음_그림에서_바로잡는다() {
    let (_fake, mut app) = board_app();
    let mut m = Model::new(100, 30);
    m.draw(&app).unwrap();
    press(&mut app, &[KeyCode::Right]);
    m.resize_mid_draw(80, 30);
    let _ = m.draw(&app);
    assert_eq!(m.vt.scrolled, 0, "{}", m.vt.rows().join("\n"));
    m.draw(&app).expect("줄인 다음 그림");
    press(&mut app, &[KeyCode::Right]);
    m.draw(&app).expect("그다음 그림");
}

#[test]
fn 그리는_도중에_창을_넓혀도_다음_그림에서_바로잡는다() {
    let (_fake, mut app) = board_app();
    let mut m = Model::new(80, 30);
    m.draw(&app).unwrap();
    press(&mut app, &[KeyCode::Right]);
    m.resize_mid_draw(100, 30);
    let _ = m.draw(&app);
    m.draw(&app).expect("넓힌 다음 그림");
    press(&mut app, &[KeyCode::Char('1')]);
    idle(&mut app);
    m.draw(&app).expect("그다음 그림");
}

#[test]
fn 두_칸_글자의_뒤_칸에_다른_것이_그려지면_앞_칸을_비운다() {
    use ratatui::layout::Rect;
    use ratatui::style::Style;
    let mut buf = Buffer::empty(Rect::new(0, 0, 7, 1));
    buf.set_string(0, 0, "가나다", Style::default());
    buf[(3, 0)].set_symbol("|");
    buf[(6, 0)].set_symbol("라");
    view::mend_wide(&mut buf);
    assert_eq!(row(&buf, 0), "가 |다 ");
}

#[test]
fn 붙여_넣은_글은_보내지도_명령으로_쓰지도_않는다() {
    use std::time::Instant;
    let fake = Fake::new();
    let mut app = app_with(&fake);
    let sends = |fake: &Arc<Fake>| {
        fake.calls()
            .iter()
            .filter(|r| matches!(r, Request::SessionSend { .. }))
            .count()
    };
    app.open_node(3);
    idle(&mut app);
    assert_eq!(app.screen, Screen::Session);

    press(&mut app, &[KeyCode::Char('i')]);
    let t0 = Instant::now();
    app.on_keys(&keys_of("첫 줄\n"), t0);
    assert!(app.typing);
    assert_eq!(app.message.text(), "첫 줄\n");
    app.on_keys(&[key(KeyCode::Enter)], t0 + Duration::from_millis(40));
    app.on_keys(&keys_of("q x s\tz\n"), t0 + Duration::from_millis(80));
    assert!(app.typing && !app.quit && app.dialog.is_none());
    assert_eq!(app.message.text(), "첫 줄\n\nq x s z\n");
    assert_eq!(sends(&fake), 0);
    app.on_keys(
        &[key(KeyCode::Enter)],
        t0 + Duration::from_millis(80) + super::app::PASTE_GAP,
    );
    assert!(matches!(app.dialog, Some(Dialog::ConfirmPasteSend)));
    assert_eq!(sends(&fake), 0);
    app.on_keys(&[key(KeyCode::Char('y'))], t0 + Duration::from_secs(1));
    assert!(!app.typing && app.dialog.is_none());
    idle_send(&fake, &mut app);
    assert_eq!(sends(&fake), 1);

    press(&mut app, &[KeyCode::Char('2')]);
    idle(&mut app);
    let before = fake.calls().len();
    let t1 = Instant::now();
    app.on_keys(&keys_of("snmq\n"), t1);
    app.on_keys(&keys_of("x"), t1 + Duration::from_millis(30));
    assert!(!app.quit && app.dialog.is_none());
    assert_eq!(fake.calls().len(), before, "{:?}", fake.calls());
    assert!(
        app.status.error && app.status.text.contains("붙여 넣은 글"),
        "{:?}",
        app.status
    );

    let t2 = t1 + Duration::from_secs(1);
    app.on_keys(&[key(KeyCode::Char('n'))], t2);
    assert!(matches!(app.dialog, Some(Dialog::NewCard { focus: 0, .. })));
    app.on_keys(&keys_of("붙인 제목\n"), t2 + Duration::from_millis(10));
    match &app.dialog {
        Some(Dialog::NewCard { fields, focus, .. }) => {
            assert_eq!(*focus, 0);
            assert_eq!(fields[0].input.text(), "붙인 제목 ");
        }
        d => panic!("{d:?}"),
    }
    assert_eq!(fake.calls().len(), before);

    press(&mut app, &[KeyCode::Esc, KeyCode::Char('1'), KeyCode::Home]);
    idle(&mut app);
    let sel = app.tree_sel;
    assert_eq!(sel, 0);
    app.on_keys(
        &[key(KeyCode::Down), key(KeyCode::Down)],
        t2 + Duration::from_secs(1),
    );
    assert_eq!(app.tree_sel, sel + 2);
}

fn idle_send(fake: &Arc<Fake>, app: &mut App) {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !fake
        .calls()
        .iter()
        .any(|r| matches!(r, Request::SessionSend { .. }))
    {
        assert!(std::time::Instant::now() < deadline, "send가 오지 않았다");
        std::thread::sleep(Duration::from_millis(10));
    }
    fake.release(false);
    idle(app);
}

fn release(c: KeyCode) -> KeyEvent {
    KeyEvent::new_with_kind(
        c,
        KeyModifiers::NONE,
        crossterm::event::KeyEventKind::Release,
    )
}

fn sent_messages(fake: &Arc<Fake>) -> Vec<String> {
    fake.calls()
        .into_iter()
        .filter_map(|r| match r {
            Request::SessionSend { message, .. } => Some(message),
            _ => None,
        })
        .collect()
}

#[test]
fn 한글_입력기가_마지막_글자와_함께_낸_엔터는_보내기다() {
    use std::time::Instant;
    let ms = Duration::from_millis;
    let fake = Fake::new();
    let mut app = app_with(&fake);
    app.open_node(3);
    idle(&mut app);
    let t = Instant::now();

    press(&mut app, &[KeyCode::Char('i')]);
    app.on_keys(&[key(KeyCode::Char('안'))], t);
    app.on_keys(
        &[key(KeyCode::Char('녕')), key(KeyCode::Enter)],
        t + ms(200),
    );
    assert!(!app.typing, "보내기여야 한다: {:?}", app.message.text());
    idle_send(&fake, &mut app);
    assert_eq!(sent_messages(&fake), vec!["안녕".to_string()]);

    press(&mut app, &[KeyCode::Char('i')]);
    app.on_keys(&[key(KeyCode::Char('안'))], t + ms(1000));
    app.on_keys(
        &[
            key(KeyCode::Char('녕')),
            release(KeyCode::Char('녕')),
            key(KeyCode::Enter),
        ],
        t + ms(1200),
    );
    assert!(!app.typing);
    idle_send(&fake, &mut app);
    assert_eq!(sent_messages(&fake).len(), 2);
    assert_eq!(sent_messages(&fake)[1], "안녕");

    press(&mut app, &[KeyCode::Char('i')]);
    app.on_keys(
        &[key(KeyCode::Char('글')), key(KeyCode::Char(' '))],
        t + ms(2000),
    );
    app.on_keys(
        &[key(KeyCode::Char('x')), key(KeyCode::Char(' '))],
        t + ms(2005),
    );
    assert_eq!(app.message.text(), "글 x ");
    app.on_keys(&[key(KeyCode::Backspace)], t + ms(2010));
    assert_eq!(app.message.text(), "글 x");
    app.message.clear();
    app.on_keys(
        &[key(KeyCode::Char('y')), key(KeyCode::Enter)],
        t + ms(3000),
    );
    assert!(!app.typing);
    idle_send(&fake, &mut app);
    assert_eq!(sent_messages(&fake)[2], "y");

    press(&mut app, &[KeyCode::Char('i')]);
    app.on_keys(&keys_of("a\nb\n"), t + ms(4000));
    assert!(app.typing);
    assert_eq!(app.message.text(), "a\nb\n");
    app.on_keys(&keys_of("다음 줄\n"), t + ms(5000));
    assert_eq!(app.message.text(), "a\nb\n다음 줄\n");
    app.on_keys(&[key(KeyCode::Backspace)], t + ms(5010));
    assert_eq!(app.message.text(), "a\nb\n다음 줄");
    app.on_keys(&[key(KeyCode::Esc)], t + ms(5020));
    assert!(!app.typing);
    assert_eq!(sent_messages(&fake).len(), 3);

    press(&mut app, &[KeyCode::Char('2')]);
    idle(&mut app);
    press(&mut app, &[KeyCode::Char('n')]);
    app.on_keys(&[key(KeyCode::Char('제'))], t + ms(6000));
    app.on_keys(
        &[
            key(KeyCode::Char('목')),
            release(KeyCode::Char('목')),
            key(KeyCode::Enter),
        ],
        t + ms(6200),
    );
    match &app.dialog {
        Some(Dialog::NewCard { fields, focus, .. }) => {
            assert_eq!(*focus, 1);
            assert_eq!(fields[0].input.text(), "제목");
        }
        d => panic!("{d:?}"),
    }
}

#[test]
fn 누르고_있는_이동_키는_붙여_넣기가_아니고_붙여_넣기_틈에도_화살표와_ctrl_c는_듣는다() {
    use super::app::is_paste;
    use std::time::Instant;
    let ms = Duration::from_millis;
    let k = |s: &str| keys_of(s);
    assert!(!is_paste(&k("녕\n")));
    assert!(!is_paste(&k("글 ")));
    assert!(!is_paste(&k("x\t")));
    assert!(!is_paste(&k("jj")));
    assert!(!is_paste(&k("kkk")));
    assert!(is_paste(&k("ab")));
    assert!(is_paste(&k("a\nb")));
    assert!(is_paste(&k("\n\n")));
    assert!(is_paste(&k("첫 줄\n")));

    let fake = Fake::new();
    let mut app = app_with(&fake);
    let t = Instant::now();
    press(&mut app, &[KeyCode::Home]);
    app.on_keys(&k("jj"), t);
    assert_eq!(app.tree_sel, 2);
    assert!(!app.status.error, "{:?}", app.status);
    app.on_keys(&k("kk"), t + ms(30));
    assert_eq!(app.tree_sel, 0);

    app.on_keys(&k("snq"), t + ms(100));
    assert!(app.status.error && !app.quit);
    app.on_keys(&[key(KeyCode::Down)], t + ms(110));
    assert_eq!(app.tree_sel, 1);
    app.on_keys(
        &[KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)],
        t + ms(120),
    );
    assert!(app.quit);
}

#[test]
fn 크기가_바뀌었다_돌아와도_크기_알림에서_지우면_바로잡는다() {
    let (_fake, mut app) = board_app();
    let mut m = Model::new(100, 30);
    m.draw(&app).unwrap();
    press(&mut app, &[KeyCode::Right]);
    m.resize_mid_draw(80, 30);
    let _ = m.draw(&app);
    m.resize(100, 30);
    m.vt.scrolled = 0;
    m.term.clear().unwrap();
    m.draw(&app).expect("지운 뒤 그림");
}

// ---------------------------------------------------------------------------------------------

struct Script {
    clock: std::cell::Cell<std::time::Instant>,
    events: std::collections::VecDeque<(std::time::Instant, crossterm::event::Event)>,
}

impl Script {
    fn new(start: std::time::Instant) -> Script {
        Script {
            clock: std::cell::Cell::new(start),
            events: Default::default(),
        }
    }
    fn keys(&mut self, at: std::time::Instant, keys: Vec<KeyEvent>) {
        for k in keys {
            self.events.push_back((at, crossterm::event::Event::Key(k)));
        }
    }
    fn spend(&self, d: Duration) {
        self.clock.set(self.clock.get() + d);
    }
}

impl super::Source for Script {
    fn poll(&mut self, timeout: Duration) -> std::io::Result<bool> {
        let now = self.clock.get();
        match self.events.front() {
            Some((at, _)) if *at <= now + timeout => {
                self.clock.set((*at).max(now));
                Ok(true)
            }
            _ => {
                self.clock.set(now + timeout);
                Ok(false)
            }
        }
    }
    fn read(&mut self) -> std::io::Result<crossterm::event::Event> {
        let (at, ev) = self.events.pop_front().expect("이벤트");
        self.clock.set(at.max(self.clock.get()));
        Ok(ev)
    }
    fn now(&self) -> std::time::Instant {
        self.clock.get()
    }
}

fn run_script(app: &mut App, src: &mut Script, draw: Duration) {
    while !src.events.is_empty() {
        super::read_input(src, app).unwrap();
        src.spend(draw);
    }
}

fn typing_app() -> (Arc<Fake>, App) {
    let fake = Fake::new();
    let mut app = app_with(&fake);
    app.open_node(3);
    idle(&mut app);
    press(&mut app, &[KeyCode::Char('i')]);
    (fake, app)
}

const BIG_PASTE: &str = "fn 메모() {\n    // 한글 주석이 든 줄\n    let 값 = 1;\n";

#[test]
fn 큰_붙여_넣기의_마지막_줄이_따로_늦게_와도_보내지_않는다() {
    use std::time::Instant;
    let ms = Duration::from_millis;
    for tail in ["}\n", "\n"] {
        let (fake, mut app) = typing_app();
        let t = Instant::now();
        let mut src = Script::new(t);
        src.keys(t + ms(5), keys_of(BIG_PASTE));
        src.keys(t + ms(6), keys_of(tail));
        run_script(&mut app, &mut src, ms(120));
        assert!(app.typing, "{tail:?}");
        assert_eq!(app.message.text(), format!("{BIG_PASTE}{tail}"));
        assert!(app.dialog.is_none());
        assert!(sent_messages(&fake).is_empty());
    }
}

#[test]
fn 붙여_넣은_글이_든_메시지는_엔터에_묻고_따로_누른_y만_보낸다() {
    use std::time::Instant;
    let ms = Duration::from_millis;
    let (fake, mut app) = typing_app();
    let t = Instant::now();
    let mut src = Script::new(t);
    src.keys(t + ms(5), keys_of(BIG_PASTE));
    src.keys(t + ms(200), keys_of("}\n"));
    run_script(&mut app, &mut src, ms(10));
    assert!(matches!(app.dialog, Some(Dialog::ConfirmPasteSend)));
    assert_eq!(app.message.text(), format!("{BIG_PASTE}}}"));
    assert!(sent_messages(&fake).is_empty());
    let shown = render(&app, 100, 30).join("\n");
    assert!(shown.contains("붙여 넣은 글이 들어 있습니다"), "{shown}");

    src.keys(t + ms(1000), keys_of("y\nyes"));
    run_script(&mut app, &mut src, ms(10));
    assert!(app.dialog.is_none() && app.typing);
    assert!(sent_messages(&fake).is_empty());
    assert!(
        app.message.text().ends_with("}y\nyes"),
        "{:?}",
        app.message.text()
    );

    src.keys(t + ms(2000), vec![key(KeyCode::Enter)]);
    run_script(&mut app, &mut src, ms(10));
    assert!(matches!(app.dialog, Some(Dialog::ConfirmPasteSend)));
    src.keys(t + ms(3000), keys_of("ab"));
    src.keys(t + ms(3010), vec![key(KeyCode::Char('y'))]);
    run_script(&mut app, &mut src, ms(10));
    assert!(app.dialog.is_none());
    assert!(sent_messages(&fake).is_empty());

    src.keys(t + ms(4000), vec![key(KeyCode::Enter)]);
    src.keys(t + ms(4500), vec![key(KeyCode::Esc)]);
    run_script(&mut app, &mut src, ms(10));
    assert!(app.dialog.is_none() && app.typing);
    src.keys(t + ms(5000), vec![key(KeyCode::Enter)]);
    src.keys(t + ms(5500), vec![key(KeyCode::Char('y'))]);
    run_script(&mut app, &mut src, ms(10));
    assert!(!app.typing);
    idle_send(&fake, &mut app);
    assert_eq!(sent_messages(&fake).len(), 1);
    assert!(sent_messages(&fake)[0].starts_with("fn 메모() {"));
    assert!(!app.message_pasted);

    src.keys(t + ms(7000), vec![key(KeyCode::Char('i'))]);
    src.keys(t + ms(7200), vec![key(KeyCode::Char('안'))]);
    src.keys(
        t + ms(7400),
        vec![
            key(KeyCode::Char('녕')),
            release(KeyCode::Char('녕')),
            key(KeyCode::Enter),
        ],
    );
    run_script(&mut app, &mut src, ms(10));
    idle_send(&fake, &mut app);
    assert_eq!(sent_messages(&fake)[1], "안녕");
}

// ---------------------------------------------------------------------------------------------

impl Script {
    fn resize(&mut self, at: std::time::Instant) {
        self.events
            .push_back((at, crossterm::event::Event::Resize(100, 30)));
    }
}

fn paste_and_ask(app: &mut App, text: &str, t: std::time::Instant) {
    app.on_keys(&keys_of(text), t);
    app.on_keys(&[key(KeyCode::Enter)], t + Duration::from_secs(1));
    assert!(matches!(app.dialog, Some(Dialog::ConfirmPasteSend)));
}

#[test]
fn 확인_상자는_한글_모드의_요와_입력기_꼴을_받고_그_글자를_넣지_않는다() {
    use std::time::Instant;
    let s = Duration::from_secs;
    let yo = KeyCode::Char('ㅛ');
    let answers: Vec<Vec<KeyEvent>> = vec![
        vec![key(yo)],
        vec![key(yo), key(KeyCode::Enter)],
        vec![key(yo), release(yo), key(KeyCode::Enter)],
        vec![key(yo), key(KeyCode::Char(' '))],
    ];
    for (i, answer) in answers.iter().enumerate() {
        let (fake, mut app) = typing_app();
        let t = Instant::now();
        paste_and_ask(&mut app, "첫 줄\n둘째 줄\n", t);
        app.on_keys(answer, t + s(2));
        assert!(app.dialog.is_none() && !app.typing, "{i}");
        idle_send(&fake, &mut app);
        assert_eq!(
            sent_messages(&fake),
            vec!["첫 줄\n둘째 줄\n".to_string()],
            "{i}"
        );
        assert_eq!(app.message.text(), "", "{i}");
    }

    let (fake, mut app) = typing_app();
    let t = Instant::now();
    paste_and_ask(&mut app, "첫 줄\n둘째 줄\n", t);
    app.on_keys(&[key(KeyCode::Char('가')), key(KeyCode::Enter)], t + s(2));
    assert!(app.dialog.is_none() && app.typing);
    assert_eq!(app.message.text(), "첫 줄\n둘째 줄\n");
    app.on_keys(&[key(KeyCode::Enter)], t + s(3));
    app.on_keys(&[key(KeyCode::Char('y')), key(KeyCode::Enter)], t + s(4));
    assert!(app.dialog.is_none() && app.typing);
    assert_eq!(app.message.text(), "첫 줄\n둘째 줄\n");
    assert!(sent_messages(&fake).is_empty());
}

#[test]
fn 확인_상자는_ctrl_y_alt_y_붙여_넣은_y와_요로_보내지_않는다() {
    use std::time::Instant;
    let s = Duration::from_secs;
    let ms = Duration::from_millis;
    let (fake, mut app) = typing_app();
    let t = Instant::now();
    paste_and_ask(&mut app, "첫 줄\n둘째 줄\n", t);
    for (i, m) in [
        KeyModifiers::CONTROL,
        KeyModifiers::ALT,
        KeyModifiers::CONTROL | KeyModifiers::SHIFT,
    ]
    .into_iter()
    .enumerate()
    {
        let at = t + s(2 + 2 * i as u64);
        for c in ['y', 'ㅛ'] {
            app.on_keys(&[KeyEvent::new(KeyCode::Char(c), m)], at);
            assert!(app.dialog.is_none(), "{m:?} {c}");
            app.on_keys(&[key(KeyCode::Enter)], at + ms(500));
            assert!(matches!(app.dialog, Some(Dialog::ConfirmPasteSend)));
        }
    }
    let before = app.message.text();
    let mut at = t + s(10);
    for (i, batch) in [
        keys_of("ㅛ 보냄\n"),
        keys_of("yㅛ"),
        vec![key(KeyCode::Char('ㅛ'))],
        vec![key(KeyCode::Char('ㅛ')), key(KeyCode::Enter)],
    ]
    .into_iter()
    .enumerate()
    {
        app.on_keys(&keys_of("ab"), at);
        app.on_keys(&batch, at + ms(10));
        assert!(app.dialog.is_none(), "{i}");
        assert!(sent_messages(&fake).is_empty(), "{i}");
        at += s(1);
        app.on_keys(&[key(KeyCode::Enter)], at);
        assert!(matches!(app.dialog, Some(Dialog::ConfirmPasteSend)), "{i}");
        at += s(1);
    }
    assert!(app.message.text().starts_with(&before));
    assert!(sent_messages(&fake).is_empty());
    app.on_keys(
        &[KeyEvent::new(KeyCode::Char('Y'), KeyModifiers::SHIFT)],
        at + s(1),
    );
    assert!(!app.typing);
    idle_send(&fake, &mut app);
    assert_eq!(sent_messages(&fake).len(), 1);
}

fn view_before_021(chars: &[char], cursor: usize, w: usize) -> (String, usize) {
    let shown: Vec<char> = chars
        .iter()
        .map(|&c| if c == '\n' { '/' } else { c })
        .collect();
    let w = w.max(2);
    let mut start = 0;
    let before = |from: usize| -> usize {
        shown[from..cursor]
            .iter()
            .map(|&c| super::text::char_width(c))
            .sum()
    };
    while start < cursor && before(start) + 1 > w {
        start += 1;
    }
    let mut out = String::new();
    let mut used = 0;
    for &c in &shown[start..] {
        let cw = super::text::char_width(c);
        if used + cw > w {
            break;
        }
        used += cw;
        out.push(c);
    }
    (out, before(start))
}

#[test]
fn 긴_메시지도_입력_칸과_확인_상자를_바로_그린다() {
    use std::time::Instant;
    for text in [
        "",
        "a",
        "안녕",
        "ab\ncd",
        "한글 abc\n둘째 줄 가나다라마바사",
        "e\u{301}x한",
    ] {
        let chars: Vec<char> = text.chars().collect();
        for cursor in 0..=chars.len() {
            for w in 0..12 {
                let mut input = super::text::Input::default();
                input.set(text);
                for _ in cursor..chars.len() {
                    input.left();
                }
                assert_eq!(
                    input.view(w),
                    view_before_021(&chars, cursor, w),
                    "{text:?} {cursor} {w}"
                );
            }
        }
    }

    let (_fake, mut app) = typing_app();
    let t = Instant::now();
    let mut text = String::new();
    while text.chars().count() < 26_000 {
        text.push_str("    // 한글 주석이 든 줄 abc\n");
    }
    paste_and_ask(&mut app, &text, t);
    let n = app.message.text().chars().count();
    assert!(n >= 26_000);
    let begin = Instant::now();
    let shown = render(&app, 100, 30).join("\n");
    let took = begin.elapsed();
    eprintln!("{n}자 메시지, 확인 상자 그리기 한 번: {took:?}");
    assert!(shown.contains("붙여 넣은 글이 들어 있습니다"));
    assert!(took < Duration::from_millis(1000), "{took:?}");
}

fn run_script_times(app: &mut App, src: &mut Script, draw: Duration) -> Vec<std::time::Instant> {
    let mut times = vec![];
    while !src.events.is_empty() {
        super::read_input(src, app).unwrap();
        times.push(src.clock.get());
        src.spend(draw);
    }
    times
}

#[test]
fn 붙여_넣기_뒤_입력이_이어져도_그리기를_멈추지_않고_늦은_끝_줄은_보내지_않는다() {
    use std::time::Instant;
    let ms = Duration::from_millis;
    let draw = ms(120);
    let longest_wait = |times: &[Instant]| {
        times
            .windows(2)
            .map(|w| w[1].duration_since(w[0]))
            .max()
            .unwrap_or(Duration::MAX)
    };

    let (fake, mut app) = typing_app();
    let t = Instant::now();
    let mut src = Script::new(t);
    src.keys(t + ms(5), keys_of(BIG_PASTE));
    let mut at = t + ms(30);
    while at < t + ms(1500) {
        src.keys(at, vec![key(KeyCode::Char('x'))]);
        at += ms(30);
    }
    src.keys(at - ms(29), keys_of("}\n"));
    let times = run_script_times(&mut app, &mut src, draw);
    let limit = super::HOLD_MAX + draw + super::app::PASTE_GAP;
    assert!(longest_wait(&times) <= limit, "{:?}", longest_wait(&times));
    assert!(times.len() >= 5, "{}", times.len());
    assert!(app.typing && app.dialog.is_none());
    assert!(app.message.text().ends_with("x}\n"));
    assert!(sent_messages(&fake).is_empty());

    let (fake, mut app) = board_app();
    let t = Instant::now();
    let mut src = Script::new(t);
    src.keys(t + ms(5), keys_of("snq\nabc"));
    let mut at = t + ms(20);
    while at < t + ms(1000) {
        src.resize(at);
        at += ms(20);
    }
    src.keys(at - ms(19), keys_of("n\n"));
    let times = run_script_times(&mut app, &mut src, draw);
    assert!(longest_wait(&times) <= limit, "{:?}", longest_wait(&times));
    assert!(times.len() >= 4, "{}", times.len());
    assert!(app.dialog.is_none() && !app.quit);
    assert!(app.status.error, "{}", app.status.text);
    let _ = fake;

    src.keys(src.clock.get() + ms(500), vec![key(KeyCode::Char('n'))]);
    run_script_times(&mut app, &mut src, draw);
    assert!(matches!(app.dialog, Some(Dialog::NewCard { .. })));
}

// ---------------------------------------------------------------------------------------------

#[test]
fn 확인_상자에서_빨리_누른_요와_esc는_글자를_넣지_않고_보내지_않는다() {
    use std::time::Instant;
    let s = Duration::from_secs;
    let (fake, mut app) = typing_app();
    let t = Instant::now();
    paste_and_ask(&mut app, "첫 줄\n둘째 줄\n", t);
    let yo = KeyCode::Char('ㅛ');
    for (i, batch) in [
        vec![key(yo), key(KeyCode::Esc)],
        vec![key(yo), release(yo), key(KeyCode::Esc)],
        vec![key(KeyCode::Char('y')), key(KeyCode::Esc)],
        vec![key(KeyCode::Esc), key(yo)],
    ]
    .into_iter()
    .enumerate()
    {
        app.on_keys(&batch, t + s(2 + 2 * i as u64));
        assert!(app.dialog.is_none() && app.typing, "{i}");
        assert_eq!(app.message.text(), "첫 줄\n둘째 줄\n", "{i}");
        assert!(app.status.error, "{i}");
        assert!(app.status.text.contains("y(한글 모드는 ㅛ) 하나만"), "{i}");
        assert!(!app.paste_pending(), "{i}");
        app.on_keys(&[key(KeyCode::Enter)], t + s(3 + 2 * i as u64));
        assert!(matches!(app.dialog, Some(Dialog::ConfirmPasteSend)), "{i}");
    }
    assert!(sent_messages(&fake).is_empty());
    app.on_keys(&keys_of("ab"), t + s(20));
    assert!(app.dialog.is_none());
    assert_eq!(app.message.text(), "첫 줄\n둘째 줄\nab");
    assert!(sent_messages(&fake).is_empty());
}

#[test]
fn 낱말_단위_줄_나눔은_쉼표와_마침표를_줄_머리에_두지_않는다() {
    use super::text::wrap_words;
    let msgs = [
        "여러 키나 붙여 넣은 글이 함께 들어와 보내지 않았습니다. 보내려면 Enter를 누른 뒤 y(한글 모드는 ㅛ) 하나만 누르십시오.",
        "붙여 넣은 글이 들어 있습니다(1234자). 보내려면 y(한글 모드는 ㅛ), 계속 쓰려면 Esc.",
    ];
    for m in msgs {
        for w in 17..=120 {
            let lines = wrap_words(m, w);
            for l in &lines {
                assert!(width(l) <= w, "{w}: {l:?}");
                assert!(
                    !l.starts_with([',', '.', ')', ' ']),
                    "{w}: 줄 머리 {l:?} in {lines:?}"
                );
            }
            assert_eq!(lines.join(" "), m, "{w}");
        }
    }
    assert_eq!(
        wrap_words("가나다라마바 끝.", 6),
        vec!["가나다", "라마바", "끝."]
    );
    assert_eq!(wrap_words("첫 줄\n둘째", 20), vec!["첫 줄", "둘째"]);
}

#[test]
fn 화면_100칸에서_확인_상자와_알림은_쉼표로_줄을_시작하지_않는다() {
    use std::time::Instant;
    for w in [60u16, 80, 100, 120] {
        let (_fake, mut app) = typing_app();
        let t = Instant::now();
        paste_and_ask(&mut app, "첫 줄\n둘째 줄\n", t);
        let shown = render(&app, w, 30);
        assert!(shown.join("\n").contains("ㅛ"), "{w}");
        for l in &shown {
            let inner = l.trim_start_matches(['|', ' ']);
            assert!(!inner.starts_with([',', '.']), "{w}: {l:?}");
        }
        app.on_keys(
            &[key(KeyCode::Char('ㅛ')), key(KeyCode::Esc)],
            t + Duration::from_secs(2),
        );
        let shown = render(&app, w, 30);
        let all = shown.join("\n");
        assert!(all.contains("하나만"), "{w}: {all}");
        for l in &shown {
            assert!(!l.trim_start().starts_with([',', '.']), "{w}: {l:?}");
        }
    }
}

fn onboard_app() -> (Arc<Fake>, App) {
    let fake = Fake::new();
    let mut app = App::new(fake.clone(), TurnOptions::default());
    let spec = crate::onboard::spec_static().unwrap();
    app.start_onboard(super::onboard::Onboard::new(spec, None));
    (fake, app)
}

fn ob(app: &App) -> &super::onboard::Onboard {
    app.onboard.as_ref().expect("온보딩 중")
}

fn question_id(app: &App) -> String {
    use crate::onboard::flow::Step;
    let o = ob(app);
    match &o.step {
        Some(Step::Ask(at)) => o.flow.question(*at).id.clone(),
        Some(Step::More(_)) => "(더)".into(),
        None => "(끝)".into(),
    }
}

fn pick(app: &mut App, label: &str) {
    let entries = ob(app).entries();
    let i = entries
        .iter()
        .position(|e| e.label().contains(label))
        .unwrap_or_else(|| panic!("보기 {label:?}이 없다: {entries:?}"));
    while ob(app).sel > i {
        app.on_key(key(KeyCode::Up));
    }
    while ob(app).sel < i {
        app.on_key(key(KeyCode::Down));
    }
    app.on_key(key(KeyCode::Enter));
}

fn answer_rest(app: &mut App, text: &str) {
    use crate::onboard::flow::Entry;
    let mut guard = 0;
    while ob(app).stage == super::onboard::Stage::Ask {
        guard += 1;
        assert!(guard < 200, "질문이 끝나지 않는다");
        let entries = ob(app).entries();
        let before = ob(app).flow.answered();
        match entries.first() {
            Some(Entry::More(_)) => pick(app, "다 넣었다"),
            Some(Entry::Text) => {
                if let Some(e) = entries
                    .iter()
                    .find(|e| matches!(e, Entry::Name(_) | Entry::Skip(_)))
                {
                    pick(app, &e.label());
                } else {
                    typ(app, text);
                    app.on_key(key(KeyCode::Enter));
                }
            }
            _ => app.on_key(key(KeyCode::Enter)),
        }
        assert!(
            ob(app).flow.answered() > before || ob(app).stage != super::onboard::Stage::Ask,
            "답이 들어가지 않았다: {:?} {:?}",
            question_id(app),
            ob(app).error
        );
    }
}

#[test]
fn 온보딩_화면은_질문과_추천_보기를_그리고_ctrl_c는_아무것도_쓰지_않는다() {
    let (fake, mut app) = onboard_app();
    let shown = render(&app, 100, 30).join("\n");
    assert!(
        shown.contains("연결된 회사 지식 저장소가 없습니다"),
        "{shown}"
    );
    assert!(shown.contains("새 회사 지식 저장소 만들기"), "{shown}");
    assert!(shown.contains("모델을 부르지 않습니다"), "{shown}");
    assert!(view::hint(&app).contains("Ctrl+C"));
    assert!(!shown.contains("1 트리"), "{shown}");
    app.on_key(key(KeyCode::Char('q')));
    assert!(!app.quit);

    app.on_key(key(KeyCode::Enter));
    assert_eq!(question_id(&app), "company_name");
    typ(&mut app, "프랙스젠 주식회사");
    let shown = render(&app, 100, 30).join("\n");
    assert!(shown.contains("프랙스젠 주식회사"), "{shown}");
    app.on_key(key(KeyCode::Enter));
    assert_eq!(question_id(&app), "business_line");
    typ(&mut app, "웹과 앱을 만든다.");
    app.on_key(key(KeyCode::Enter));
    assert_eq!(question_id(&app), "business_kinds");
    assert!(!render(&app, 100, 40).join("\n").contains("직접 입력"));
    let shown = render(&app, 100, 30).join("\n");
    assert!(shown.contains("[ ] "), "{shown}");
    app.on_key(key(KeyCode::Char(' ')));
    app.on_key(key(KeyCode::Down));
    app.on_key(key(KeyCode::Char(' ')));
    assert!(render(&app, 100, 30).join("\n").contains("[x] "));
    app.on_key(key(KeyCode::Enter));
    assert_eq!(question_id(&app), "people_mode");
    assert_eq!(
        ob(&app)
            .flow
            .answers
            .get("business_line")
            .map(|a| a.val.clone()),
        Some(crate::onboard::flow::Val::Text("웹과 앱을 만든다".into()))
    );
    app.on_key(key(KeyCode::Esc));
    assert_eq!(question_id(&app), "business_kinds");
    app.on_key(key(KeyCode::Enter));
    assert_eq!(question_id(&app), "people_mode");

    for (w, h) in [(50u16, 14u16), (80, 24), (200, 60)] {
        let shown = render(&app, w, h).join("\n");
        assert!(shown.contains("결정"), "{w}x{h}: {shown}");
    }

    app.on_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert!(app.quit);
    assert!(fake.calls().is_empty(), "{:?}", fake.calls());
}

#[test]
fn 온보딩에서_붙여_넣은_글은_글_칸에만_들어가고_답을_내지_않는다() {
    use std::time::Instant;
    let s = Duration::from_secs;
    let (fake, mut app) = onboard_app();
    let t = Instant::now();
    app.on_keys(&[key(KeyCode::Enter)], t);
    assert_eq!(question_id(&app), "company_name");
    app.on_keys(&keys_of("acme\n둘째 줄\n"), t + s(1));
    assert_eq!(question_id(&app), "company_name");
    assert_eq!(ob(&app).input.text(), "acme 둘째 줄 ");
    app.on_keys(&[key(KeyCode::Enter)], t + s(1) + Duration::from_millis(10));
    assert_eq!(question_id(&app), "company_name");
    for _ in 0..3 {
        app.on_keys(&[key(KeyCode::Backspace)], t + s(2));
    }
    app.on_keys(&[key(KeyCode::Enter)], t + s(3));
    assert_eq!(question_id(&app), "business_line");
    assert!(
        ob(&app)
            .flow
            .answers
            .get("company_name")
            .is_some_and(|a| a.val == crate::onboard::flow::Val::Text("acme 둘째".into()))
    );

    for (i, c) in "게임".chars().enumerate() {
        app.on_keys(&[key(KeyCode::Char(c))], t + s(4 + i as u64));
    }
    app.on_keys(&[key(KeyCode::Enter)], t + s(7));
    assert_eq!(question_id(&app), "business_kinds");

    app.on_keys(&keys_of("a b\n\n"), t + s(9));
    assert_eq!(question_id(&app), "business_kinds");
    assert!(ob(&app).picked.is_empty());
    assert!(
        ob(&app)
            .error
            .as_deref()
            .is_some_and(|e| e.contains("붙여 넣은 글"))
    );

    let (_f2, mut app2) = onboard_app();
    app2.on_keys(&[key(KeyCode::Enter)], t);
    for (i, c) in "프랙스".chars().enumerate() {
        app2.on_keys(&[key(KeyCode::Char(c))], t + s(1 + i as u64));
    }
    app2.on_keys(
        &[
            key(KeyCode::Char('젠')),
            release(KeyCode::Char('젠')),
            key(KeyCode::Enter),
        ],
        t + s(9),
    );
    assert_eq!(question_id(&app2), "business_line");
    assert!(fake.calls().is_empty());
}

#[test]
fn 온보딩은_위치를_고르기_전에는_쓰지_않고_비어_있지_않은_폴더는_거절한다() {
    use super::onboard::Stage;
    let (fake, mut app) = onboard_app();
    app.on_key(key(KeyCode::Enter));
    typ(&mut app, "시험 회사");
    app.on_key(key(KeyCode::Enter));
    answer_rest(&mut app, "값");
    assert_eq!(ob(&app).stage, Stage::Location);
    assert!(ob(&app).input.text().ends_with("시험 회사 지식 저장소"));

    struct Gone(std::path::PathBuf);
    impl Drop for Gone {
        fn drop(&mut self) {
            crate::scratch::clean(&self.0);
        }
    }
    let guard = Gone(std::env::temp_dir().join(format!(
        "dendra 시험 온보딩 화면 {}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    )));
    let root = guard.0.clone();
    let full = root.join(dendra_core::paths::native(r"차 있는\폴더"));
    std::fs::create_dir_all(&full).unwrap();
    std::fs::write(full.join("메모.txt"), "x").unwrap();
    let set = |app: &mut App, p: &std::path::Path| {
        for _ in 0..300 {
            app.on_key(key(KeyCode::Backspace));
        }
        typ(app, p.to_str().unwrap());
        app.on_key(key(KeyCode::Enter));
    };
    set(&mut app, &full);
    assert_eq!(ob(&app).stage, Stage::Location);
    assert!(
        ob(&app)
            .error
            .as_deref()
            .is_some_and(|e| e.contains("비어 있지 않은"))
    );
    let target = root.join(dendra_core::paths::native(r"새 지식\저장소"));
    for _ in 0..300 {
        app.on_key(key(KeyCode::Backspace));
    }
    let t = std::time::Instant::now();
    app.on_keys(&keys_of(&format!("{}\n", target.display())), t);
    assert_eq!(ob(&app).stage, Stage::Location);
    app.on_keys(&[key(KeyCode::Backspace)], t + Duration::from_secs(1));
    app.on_keys(&[key(KeyCode::Enter)], t + Duration::from_secs(2));
    assert_eq!(ob(&app).stage, Stage::Confirm, "{:?}", ob(&app).error);
    let shown = render(&app, 100, 30).join("\n");
    assert!(shown.contains("만들기"), "{shown}");
    assert!(
        shown.contains(&dendra_core::paths::native(r"지식\저장소")),
        "{shown}"
    );
    app.on_key(key(KeyCode::Esc));
    assert_eq!(ob(&app).stage, Stage::Location);
    assert!(!target.exists());
    app.on_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert!(app.quit);
    assert!(!target.exists());
    assert!(fake.calls().is_empty());
}

#[test]
fn 온보딩에서_이미_있는_저장소를_연결하면_보통_화면으로_돌아간다() {
    use super::onboard::Stage;
    let (fake, mut app) = onboard_app();
    app.on_key(key(KeyCode::Down));
    app.on_key(key(KeyCode::Enter));
    assert_eq!(ob(&app).stage, Stage::Connect);
    app.on_key(key(KeyCode::Enter));
    assert!(ob(&app).error.is_some());
    let typed = if cfg!(windows) {
        r"C:\회사 자료\지식 저장소"
    } else {
        "/srv/회사 자료/지식 저장소"
    };
    typ(&mut app, typed);
    app.on_key(key(KeyCode::Enter));
    idle(&mut app);
    assert_eq!(ob(&app).stage, Stage::Done);
    let shown = render(&app, 100, 30).join("\n");
    assert!(shown.contains("연결했습니다"), "{shown}");
    app.on_key(key(KeyCode::Enter));
    assert!(app.onboard.is_none());
    idle(&mut app);
    assert!(fake.calls().iter().any(|r| matches!(
        r,
        Request::KnowledgeConnect { path, .. } if path == typed
    )));
    assert!(
        !fake
            .calls()
            .iter()
            .any(|r| matches!(r, Request::SessionSend { .. }))
    );
    assert!(!app.nodes.is_empty());
}
