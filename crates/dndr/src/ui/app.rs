use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use dendra_core::adapter::TurnOptions;
use dendra_core::board::{Card, Change, STATES, State};
use dendra_core::proto::TurnReport;
use dendra_core::report::Report;
use dendra_core::store::{LedgerEntry, Node};
use dendra_core::t;

use super::action::{self, Api, BoardData, SessionView};
use super::onboard::{Effect, Onboard, Stage};
use super::text::Input;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Tree,
    Board,
    Session,
    Report,
}

pub const SCREENS: [(Screen, char, &str); 4] = [
    (Screen::Tree, '1', "트리"),
    (Screen::Board, '2', "보드"),
    (Screen::Session, '3', "세션"),
    (Screen::Report, '4', "보고"),
];

pub fn screen_name(s: Screen) -> &'static str {
    match s {
        Screen::Tree => t!("트리"),
        Screen::Board => t!("보드"),
        Screen::Session => t!("세션"),
        Screen::Report => t!("보고"),
    }
}

pub fn state_name(s: State) -> &'static str {
    match dendra_core::lang::ui() {
        dendra_core::lang::Lang::Ko => s.as_str(),
        dendra_core::lang::Lang::En => match s {
            State::Waiting => "waiting",
            State::Doing => "doing",
            State::Review => "review",
            State::Blocked => "blocked",
            State::Done => "done",
            State::Cancelled => "canceled",
            State::Ended => "ended",
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Job {
    Tree,
    Board,
    Session(i64),
    Action,
    Send(i64),
    Interrupt(i64),
    Onboard,
    Hr,
}

type Task = Box<dyn FnOnce(&dyn Api) -> Msg + Send>;

enum Msg {
    Tree(Result<(Vec<Node>, Vec<i64>), String>),
    Board(Result<BoardData, String>),
    Session(i64, Result<SessionView, String>),
    Changed(Result<Change, String>),
    Opened(Result<(Node, Change), String>),
    Sent(i64, Result<(TurnReport, Option<LedgerEntry>), String>),
    Interrupted(i64, Option<u64>, Result<(), String>),
    Onboarded(Result<Vec<String>, String>),
    Hr(bool, Result<(bool, String), String>),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub text: String,
    pub error: bool,
}

#[derive(Debug, Clone)]
pub struct Field {
    pub label: &'static str,
    pub input: Input,
}

impl Field {
    fn new(label: &'static str) -> Self {
        Field {
            label,
            input: Input::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arg {
    By,
    Waiting,
    Reason,
}

#[derive(Debug, Clone)]
pub enum Dialog {
    NewCard {
        fields: [Field; 3],
        focus: usize,
        conditions: Vec<String>,
    },
    MoveChoose {
        card: Box<Card>,
        sel: usize,
    },
    MoveFields {
        card: Box<Card>,
        to: State,
        fields: Vec<(Arg, Field)>,
        focus: usize,
    },
    Check {
        card: Box<Card>,
        sel: usize,
    },
    ConfirmQuit,
    ConfirmPasteSend,
    ConfirmHr,
}

pub fn move_fields(to: State) -> Vec<(Arg, Field)> {
    let f = |a, l| (a, Field::new(l));
    match to {
        State::Doing => vec![f(
            Arg::By,
            t!("작업한 쪽 --by (선택. 사람 이름이나 노드 N)"),
        )],
        State::Review => vec![f(
            Arg::By,
            t!("작업한 쪽 --by (작업한 쪽 기록이 없으면 필요)"),
        )],
        State::Done => vec![f(
            Arg::By,
            t!("확인한 쪽 --by (필요. 작업하지 않은 사람이나 노드)"),
        )],
        State::Blocked => vec![
            f(
                Arg::Waiting,
                t!("기다리는 것 --waiting (필요. 누구의 무엇)"),
            ),
            f(Arg::By, t!("옮긴 쪽 --by (선택)")),
            f(Arg::Reason, t!("사유 --reason (선택)")),
        ],
        State::Cancelled => vec![
            f(Arg::Reason, t!("사유 --reason (필요)")),
            f(Arg::By, t!("승인한 쪽 --by (필요)")),
        ],
        State::Waiting => vec![
            f(Arg::By, t!("옮긴 쪽 --by (선택)")),
            f(Arg::Reason, t!("사유 --reason (선택)")),
        ],
        State::Ended => Vec::new(),
    }
}

pub const OPEN_COLUMNS: [State; 4] = [State::Waiting, State::Doing, State::Review, State::Blocked];

pub struct App {
    api: Arc<dyn Api>,
    tx: Sender<(Job, Msg)>,
    rx: Receiver<(Job, Msg)>,
    pending: BTreeSet<Job>,
    pub sending: BTreeMap<i64, u64>,
    sent_turns: u64,
    pub options: TurnOptions,

    pub screen: Screen,
    pub status: Status,
    pub dialog: Option<Dialog>,
    pub typing: bool,
    pub quit: bool,

    pub nodes: Vec<Node>,
    pub running: Vec<i64>,
    pub tree_error: Option<String>,
    pub tree_sel: usize,

    pub cards: Vec<Card>,
    pub problems: Vec<String>,
    pub board_error: Option<String>,
    pub board_loaded: bool,
    pub board_col: usize,
    pub board_row: [usize; 5],
    pub show_closed: bool,

    pub report: Option<Result<Report, String>>,
    pub report_scroll: usize,

    pub session_node: Option<i64>,
    pub session: Option<SessionView>,
    pub session_error: Option<String>,
    pub message: Input,
    pub response_scroll: usize,

    last_tree: Option<Instant>,
    last_board: Option<Instant>,
    last_session: Option<Instant>,
    paste_until: Option<Instant>,
    last_paste: bool,
    pub message_pasted: bool,
    pub onboard: Option<Onboard>,
    pub hr_stale: bool,
    pub hr_planning: bool,
}

const TREE_EVERY: Duration = Duration::from_millis(1500);
const SESSION_EVERY: Duration = Duration::from_millis(1000);
const BOARD_EVERY: Duration = Duration::from_secs(5);
pub const PASTE_GAP: Duration = Duration::from_millis(50);

impl App {
    pub fn new(api: Arc<dyn Api>, options: TurnOptions) -> Self {
        let (tx, rx) = channel();
        App {
            api,
            tx,
            rx,
            pending: BTreeSet::new(),
            sending: BTreeMap::new(),
            sent_turns: 0,
            options,
            screen: Screen::Tree,
            status: Status::default(),
            dialog: None,
            typing: false,
            quit: false,
            nodes: Vec::new(),
            running: Vec::new(),
            tree_error: None,
            tree_sel: 0,
            cards: Vec::new(),
            problems: Vec::new(),
            board_error: None,
            board_loaded: false,
            board_col: 0,
            board_row: [0; 5],
            show_closed: false,
            report: None,
            report_scroll: 0,
            session_node: None,
            session: None,
            session_error: None,
            message: Input::default(),
            response_scroll: 0,
            last_tree: None,
            last_board: None,
            last_session: None,
            paste_until: None,
            last_paste: false,
            message_pasted: false,
            onboard: None,
            hr_stale: false,
            hr_planning: false,
        }
    }

    pub fn start_onboard(&mut self, o: Onboard) {
        self.onboard = Some(o);
    }

    // ---------------------------------------------------------------------------------------

    fn spawn(&mut self, job: Job, f: impl FnOnce(&dyn Api) -> Msg + Send + 'static) -> bool {
        self.spawn_boxed(job, Box::new(f))
    }

    fn spawn_boxed(&mut self, job: Job, f: Task) -> bool {
        if !self.pending.insert(job) {
            return false;
        }
        let api = Arc::clone(&self.api);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let m = f(&*api);
            let _ = tx.send((job, m));
        });
        true
    }

    pub fn drain(&mut self) {
        while let Ok((job, m)) = self.rx.try_recv() {
            self.pending.remove(&job);
            self.apply(m);
        }
    }

    pub fn wait_idle(&mut self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while !self.pending.is_empty() {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left) {
                Ok((job, m)) => {
                    self.pending.remove(&job);
                    self.apply(m);
                }
                Err(_) => return false,
            }
        }
        true
    }

    pub fn busy(&self) -> bool {
        self.pending.contains(&Job::Action)
    }

    #[cfg(test)]
    pub fn interrupting(&self, node: i64) -> bool {
        self.pending.contains(&Job::Interrupt(node))
    }

    fn apply(&mut self, m: Msg) {
        match m {
            Msg::Tree(Ok((nodes, running))) => {
                let keep = self.selected_node().map(|n| n.id);
                self.nodes = nodes;
                self.running = running;
                self.tree_error = None;
                if let Some(id) = keep
                    && let Some(i) = self.tree_rows().iter().position(|(_, n)| n.id == id)
                {
                    self.tree_sel = i;
                }
                self.tree_sel = self.tree_sel.min(self.nodes.len().saturating_sub(1));
            }
            Msg::Tree(Err(e)) => self.tree_error = Some(e),
            Msg::Board(Ok(b)) => {
                let keep = self.selected_card().map(|c| c.file.clone());
                self.cards = b.cards;
                self.problems = b.problems;
                self.report = Some(b.report);
                self.board_error = None;
                self.board_loaded = true;
                if let Some(f) = keep {
                    self.select_card_file(&f);
                }
                self.clamp_board();
            }
            Msg::Board(Err(e)) => {
                self.board_error = Some(e.clone());
                self.board_loaded = true;
                self.report = Some(Err(e));
            }
            Msg::Session(node, r) => {
                if self.session_node == Some(node) {
                    match r {
                        Ok(v) => {
                            self.session = Some(v);
                            self.session_error = None;
                        }
                        Err(e) => self.session_error = Some(e),
                    }
                }
            }
            Msg::Changed(r) => {
                match r {
                    Ok(c) => {
                        let (text, error) = action::change_summary(&c);
                        self.status = Status { text, error };
                        if let Some(card) = c.cards.first() {
                            let f = card.file.clone();
                            if let Some(i) = self.cards.iter().position(|x| x.file == f) {
                                self.cards[i] = card.clone();
                            } else {
                                self.cards.push(card.clone());
                            }
                            self.select_card_file(&f);
                        }
                    }
                    Err(e) => self.error(e),
                }
                self.refresh_board();
                self.refresh_tree();
            }
            Msg::Opened(r) => {
                match r {
                    Ok((node, change)) => {
                        let (mut text, error) = action::change_summary(&change);
                        if text.trim().is_empty() {
                            text = t!("카드 세션: 노드 {node}", node = node.id);
                        } else {
                            text = t!(
                                "카드 세션: 노드 {node}. {text}",
                                node = node.id,
                                text = text
                            );
                        }
                        self.status = Status { text, error };
                        self.open_node(node.id);
                    }
                    Err(e) => self.error(e),
                }
                self.refresh_board();
                self.refresh_tree();
            }
            Msg::Sent(node, r) => {
                self.sending.remove(&node);
                match r {
                    Ok((report, entry)) => {
                        let mut text = t!(
                            "노드 {node}의 턴이 끝났습니다: {outcome}{cost}",
                            node = node,
                            outcome = report.outcome,
                            cost = report
                                .cost_usd
                                .map(|c| format!(", ${c:.4}"))
                                .unwrap_or_default()
                        );
                        for n in &report.notices {
                            text.push_str(&t!(" 알림: {n}", n = n));
                        }
                        self.status = Status {
                            text,
                            error: report.is_error,
                        };
                        if self.session_node == Some(node)
                            && let Some(s) = &mut self.session
                        {
                            s.last = entry.or(s.last.take());
                            self.response_scroll = 0;
                        }
                    }
                    Err(e) => self.error(e),
                }
                self.refresh_session();
                self.refresh_tree();
            }
            Msg::Hr(plan, r) => {
                self.hr_planning = false;
                match r {
                    Ok((stale, text)) => {
                        self.hr_stale = stale;
                        if plan || stale {
                            self.info(format!(
                                "{text}{}",
                                if stale { t!(" H: 다시 계획") } else { "" }
                            ));
                        }
                    }
                    Err(e) if plan => self.error(e),
                    Err(_) => {}
                }
                if plan {
                    self.refresh_tree();
                }
            }
            Msg::Onboarded(r) => {
                if let Some(o) = &mut self.onboard {
                    o.finish(r);
                }
            }
            Msg::Interrupted(node, Some(turn), _) if self.sending.get(&node) != Some(&turn) => {}
            Msg::Interrupted(node, _, r) => match r {
                Ok(()) => self.info(t!(
                    "노드 {node}에 중단 요청을 보냈습니다. 결과는 턴이 끝나면 나옵니다.",
                    node = node
                )),
                Err(e) => self.error(e),
            },
        }
    }

    fn error(&mut self, text: String) {
        self.status = Status { text, error: true };
    }

    fn info(&mut self, text: String) {
        self.status = Status { text, error: false };
    }

    // ---------------------------------------------------------------------------------------

    pub fn refresh_tree(&mut self) {
        self.last_tree = Some(Instant::now());
        self.spawn(Job::Tree, |api| Msg::Tree(action::load_tree(api)));
    }

    pub fn refresh_board(&mut self) {
        self.last_board = Some(Instant::now());
        self.spawn(Job::Board, |api| Msg::Board(action::load_board(api)));
    }

    pub fn refresh_session(&mut self) {
        self.last_session = Some(Instant::now());
        if let Some(node) = self.session_node {
            self.spawn(Job::Session(node), move |api| {
                Msg::Session(node, action::load_session(api, node))
            });
        }
    }

    pub fn refresh_all(&mut self) {
        self.refresh_tree();
        self.refresh_board();
        self.hr_job(false);
    }

    fn hr_job(&mut self, plan: bool) -> bool {
        let op = if plan {
            dendra_core::proto::hr::HrOp::Plan {
                note: None,
                model: self.options.model.clone(),
                scope: None,
            }
        } else {
            dendra_core::proto::hr::HrOp::Status
        };
        self.spawn(Job::Hr, move |api| Msg::Hr(plan, action::hr(api, op)))
    }

    fn refresh_current(&mut self) {
        match self.screen {
            Screen::Tree => self.refresh_tree(),
            Screen::Board | Screen::Report => self.refresh_board(),
            Screen::Session => {
                self.refresh_session();
                self.refresh_tree();
            }
        }
    }

    pub fn tick(&mut self, now: Instant) {
        if self.onboard.is_some() {
            return;
        }
        let due =
            |last: Option<Instant>, every| last.is_none_or(|t| now.duration_since(t) >= every);
        match self.screen {
            Screen::Tree if due(self.last_tree, TREE_EVERY) => self.refresh_tree(),
            Screen::Board if due(self.last_board, BOARD_EVERY) => self.refresh_board(),
            Screen::Session if due(self.last_session, SESSION_EVERY) => {
                self.refresh_session();
                self.refresh_tree();
            }
            _ => {}
        }
    }

    // ---------------------------------------------------------------------------------------

    pub fn tree_rows(&self) -> Vec<(usize, &Node)> {
        use std::collections::{BTreeMap, HashSet};
        let ids: HashSet<i64> = self.nodes.iter().map(|n| n.id).collect();
        let mut children: BTreeMap<Option<i64>, Vec<&Node>> = BTreeMap::new();
        for n in &self.nodes {
            let p = n.parent_id.filter(|p| ids.contains(p) && *p != n.id);
            children.entry(p).or_default().push(n);
        }
        let mut out = Vec::new();
        let mut stack: Vec<(usize, &Node)> = children
            .get(&None)
            .into_iter()
            .flatten()
            .rev()
            .map(|n| (0, *n))
            .collect();
        let mut seen = HashSet::new();
        while let Some((d, n)) = stack.pop() {
            if !seen.insert(n.id) {
                continue;
            }
            out.push((d, n));
            for c in children.get(&Some(n.id)).into_iter().flatten().rev() {
                stack.push((d + 1, c));
            }
        }
        out
    }

    pub fn selected_node(&self) -> Option<&Node> {
        self.tree_rows().get(self.tree_sel).map(|(_, n)| *n)
    }

    pub fn is_running(&self, id: i64) -> bool {
        self.running.contains(&id) || self.sending.contains_key(&id)
    }

    pub fn board_columns(&self) -> usize {
        if self.show_closed { 5 } else { 4 }
    }

    pub fn column_cards(&self, col: usize) -> Vec<&Card> {
        let mut v: Vec<&Card> = self
            .cards
            .iter()
            .filter(|c| match OPEN_COLUMNS.get(col) {
                Some(s) => c.state == Some(*s),
                None => c.state.is_none_or(|s| s.is_closed()),
            })
            .collect();
        v.sort_by(|a, b| (a.number, &a.file).cmp(&(b.number, &b.file)));
        v
    }

    pub fn selected_card(&self) -> Option<&Card> {
        self.column_cards(self.board_col)
            .get(self.board_row[self.board_col])
            .copied()
    }

    fn select_card_file(&mut self, file: &str) {
        for col in 0..5 {
            if let Some(i) = self.column_cards(col).iter().position(|c| c.file == file) {
                if col == 4 && !self.show_closed {
                    continue;
                }
                self.board_col = col;
                self.board_row[col] = i;
                return;
            }
        }
    }

    fn clamp_board(&mut self) {
        self.board_col = self.board_col.min(self.board_columns() - 1);
        for col in 0..5 {
            let n = self.column_cards(col).len();
            self.board_row[col] = self.board_row[col].min(n.saturating_sub(1));
        }
    }

    pub fn waiting_of(&self, card: &Card) -> Option<String> {
        if card.state != Some(State::Blocked) {
            return None;
        }
        let r = self.report.as_ref()?.as_ref().ok()?;
        let b = r
            .decisions
            .blocked
            .iter()
            .find(|b| b.card.file == card.file)?;
        Some(
            b.waiting
                .clone()
                .unwrap_or_else(|| t!("(기록 없음)").into()),
        )
    }

    pub fn open_node(&mut self, id: i64) {
        if self.session_node != Some(id) {
            self.session = None;
            self.session_error = None;
            self.response_scroll = 0;
        }
        self.session_node = Some(id);
        self.screen = Screen::Session;
        if let Some(i) = self.tree_rows().iter().position(|(_, n)| n.id == id) {
            self.tree_sel = i;
        }
        self.refresh_session();
    }

    // ---------------------------------------------------------------------------------------

    pub fn on_keys(&mut self, keys: &[KeyEvent], now: Instant) {
        let keys: Vec<KeyEvent> = keys
            .iter()
            .filter(|k| k.kind != KeyEventKind::Release)
            .copied()
            .collect();
        let in_gap = self.paste_until.is_some_and(|t| now < t);
        if keys.is_empty() {
            self.last_paste = in_gap;
            return;
        }
        let mut paste = is_paste(&keys) || in_gap;
        if !paste && matches!(self.dialog, Some(Dialog::ConfirmPasteSend)) && is_ime_shape(&keys) {
            self.dialog = None;
            self.last_paste = false;
            if keys[0].code == KeyCode::Char('ㅛ') {
                self.send_message();
            } else {
                self.info(t!("보내지 않았습니다. 계속 쓰십시오.").into());
            }
            return;
        }
        if matches!(self.dialog, Some(Dialog::ConfirmPasteSend)) && (paste || keys.len() != 1) {
            self.dialog = None;
            self.error(
                t!("여러 키나 붙여 넣은 글이 함께 들어와 보내지 않았습니다. 보내려면 Enter를 누른 뒤 y(한글 모드는 ㅛ) 하나만 누르십시오.")
                    .into(),
            );
            if !paste {
                self.last_paste = false;
                return;
            }
            paste = true;
        }
        self.last_paste = paste;
        if !paste {
            for k in keys {
                self.on_key(k);
            }
            return;
        }
        self.paste_until = Some(now + PASTE_GAP);
        let mut dropped = 0;
        for k in keys {
            if !is_texty(&k) {
                self.on_key(k);
            } else if !self.on_paste_key(k) {
                dropped += 1;
            }
        }
        if dropped > 0 && self.onboard.is_some() {
            if let Some(o) = &mut self.onboard {
                o.error = Some(t!(
                    "한 번에 들어온 글자 키 {dropped}개를 붙여 넣은 글로 보고 버렸습니다. 붙여 넣은 글은 글 칸에만 \
                     들어갑니다. 보기는 키를 하나씩 눌러 고르십시오.",
                    dropped = dropped
                ));
            }
        } else if dropped > 0 && !self.typing && self.dialog.is_none() {
            self.error(t!(
                "한 번에 들어온 글자 키 {dropped}개를 붙여 넣은 글로 보고 버렸습니다. 글은 메시지 칸(i)이나 \
                 대화 상자의 칸에서만 받습니다. 명령 키는 하나씩 누르십시오.",
                dropped = dropped
            ));
        }
    }

    fn on_paste_key(&mut self, key: KeyEvent) -> bool {
        let c = match key.code {
            KeyCode::Char(c) => c,
            KeyCode::Enter => '\n',
            KeyCode::Tab => ' ',
            _ => return false,
        };
        if let Some(o) = &mut self.onboard {
            return o.paste_char(c);
        }
        if self.typing {
            self.message.insert(c);
            self.message_pasted = true;
            return true;
        }
        let field = match &mut self.dialog {
            Some(Dialog::NewCard { fields, focus, .. }) => Some(&mut fields[*focus].input),
            Some(Dialog::MoveFields { fields, focus, .. }) => Some(&mut fields[*focus].1.input),
            _ => None,
        };
        match field {
            Some(input) => {
                input.insert(if c == '\n' { ' ' } else { c });
                true
            }
            None => false,
        }
    }

    pub fn paste_pending(&self) -> bool {
        self.last_paste
    }

    pub fn paste_end(&mut self) {
        self.last_paste = false;
    }

    pub fn paste_touch(&mut self, now: Instant) -> bool {
        if self.last_paste {
            self.paste_until = Some(now + PASTE_GAP);
        }
        self.last_paste
    }

    pub fn on_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if self.onboard.is_some() {
            return self.on_onboard_key(key, ctrl);
        }
        if ctrl && matches!(key.code, KeyCode::Char('c' | 'C')) {
            if self.dialog.is_some() {
                self.dialog = None;
            } else if self.typing {
                self.typing = false;
            } else {
                self.request_quit();
            }
            return;
        }
        if self.dialog.is_some() {
            self.on_dialog_key(key);
            return;
        }
        if self.typing {
            self.on_typing_key(key);
            return;
        }
        match key.code {
            KeyCode::Char('q') => return self.request_quit(),
            KeyCode::Char('r') => {
                self.refresh_current();
                self.info(t!("새로 읽는 중입니다.").into());
                return;
            }
            KeyCode::Char('H') => return self.dialog = Some(Dialog::ConfirmHr),
            KeyCode::Tab => return self.go(self.screen_index() + 1),
            KeyCode::BackTab => return self.go(self.screen_index() + 3),
            KeyCode::Char(c) if ('1'..='4').contains(&c) => {
                return self.go(c as usize - '1' as usize);
            }
            _ => {}
        }
        match self.screen {
            Screen::Tree => self.on_tree_key(key),
            Screen::Board => self.on_board_key(key),
            Screen::Session => self.on_session_key(key),
            Screen::Report => self.on_report_key(key),
        }
    }

    fn on_onboard_key(&mut self, key: KeyEvent, ctrl: bool) {
        let Some(o) = &mut self.onboard else { return };
        if ctrl && matches!(key.code, KeyCode::Char('c' | 'C')) {
            if o.stage == Stage::Working {
                o.error = Some(t!("만드는 중이라 끌 수 없습니다. 끝나면 다시 누르십시오.").into());
            } else {
                self.quit = true;
            }
            return;
        }
        match o.key(key) {
            Effect::None => {}
            Effect::Close => {
                self.onboard = None;
                self.info(
                    t!("회사 지식 저장소가 연결됐습니다. 트리와 보드를 읽는 중입니다.").into(),
                );
                self.refresh_all();
            }
            Effect::Create { answers, repo } => {
                let spec = o.flow.spec;
                self.spawn(Job::Onboard, move |api| {
                    Msg::Onboarded(action::onboard_create(api, spec, &answers, &repo))
                });
            }
            Effect::Connect(path, anyway) => {
                self.spawn(Job::Onboard, move |api| {
                    Msg::Onboarded(action::connect(api, &path, None, anyway).and_then(
                        |r| match r {
                            action::Connected::Done(p) => Ok(vec![
                                t!("지식 저장소를 연결했습니다: {p}", p = p),
                                t!("파일은 바꾸지 않았습니다.").into(),
                            ]),
                            action::Connected::Ask(p) => Err(format!(
                                "{} {}",
                                action::connect_ask(&p),
                                crate::ui::onboard::connect_again()
                            )),
                        },
                    ))
                });
            }
            Effect::Resume { start, answers } => {
                let spec = o.flow.spec;
                self.spawn(Job::Onboard, move |api| {
                    Msg::Onboarded(action::onboard_resume(api, spec, &start, &answers))
                });
            }
        }
    }

    fn screen_index(&self) -> usize {
        SCREENS
            .iter()
            .position(|(s, _, _)| *s == self.screen)
            .unwrap_or(0)
    }

    fn go(&mut self, i: usize) {
        let s = SCREENS[i % SCREENS.len()].0;
        self.screen = s;
        match s {
            Screen::Tree => self.refresh_tree(),
            Screen::Board | Screen::Report => self.refresh_board(),
            Screen::Session => {
                if self.session_node.is_none()
                    && let Some(id) = self.selected_node().map(|n| n.id)
                {
                    self.session_node = Some(id);
                }
                self.refresh_session();
            }
        }
    }

    fn request_quit(&mut self) {
        if self.sending.is_empty() && !self.hr_planning {
            self.quit = true;
        } else {
            self.dialog = Some(Dialog::ConfirmQuit);
        }
    }

    fn on_tree_key(&mut self, key: KeyEvent) {
        let n = self.nodes.len();
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.tree_sel = self.tree_sel.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => {
                self.tree_sel = (self.tree_sel + 1).min(n.saturating_sub(1))
            }
            KeyCode::PageUp => self.tree_sel = self.tree_sel.saturating_sub(10),
            KeyCode::PageDown => self.tree_sel = (self.tree_sel + 10).min(n.saturating_sub(1)),
            KeyCode::Home => self.tree_sel = 0,
            KeyCode::End => self.tree_sel = n.saturating_sub(1),
            KeyCode::Enter => {
                if let Some(id) = self.selected_node().map(|n| n.id) {
                    self.open_node(id);
                }
            }
            _ => {}
        }
    }

    fn on_board_key(&mut self, key: KeyEvent) {
        let cols = self.board_columns();
        let col = self.board_col;
        let len = self.column_cards(col).len();
        match key.code {
            KeyCode::Left | KeyCode::Char('h') => self.board_col = col.saturating_sub(1),
            KeyCode::Right | KeyCode::Char('l') => self.board_col = (col + 1).min(cols - 1),
            KeyCode::Up | KeyCode::Char('k') => {
                self.board_row[col] = self.board_row[col].saturating_sub(1)
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.board_row[col] = (self.board_row[col] + 1).min(len.saturating_sub(1))
            }
            KeyCode::Char('z') => {
                self.show_closed = !self.show_closed;
                self.clamp_board();
            }
            KeyCode::Char('n') => {
                self.dialog = Some(Dialog::NewCard {
                    fields: [
                        Field::new(t!("제목 (필요)")),
                        Field::new(t!("서비스 (선택)")),
                        Field::new(t!("완료 조건 (Enter로 하나씩 더한다)")),
                    ],
                    focus: 0,
                    conditions: Vec::new(),
                })
            }
            KeyCode::Char('m') => match self.selected_card() {
                Some(c) => {
                    let first = c
                        .state
                        .and_then(|s| s.next().first().copied())
                        .and_then(|s| STATES.iter().position(|x| *x == s))
                        .unwrap_or(0);
                    self.dialog = Some(Dialog::MoveChoose {
                        card: Box::new(c.clone()),
                        sel: first,
                    });
                }
                None => self.error(t!("고른 카드가 없습니다.").into()),
            },
            KeyCode::Char('c') => match self.selected_card() {
                Some(c) if c.conditions.is_empty() => self.error(t!(
                    "카드 {no}에 완료 조건이 없습니다.",
                    no = format!("{:03}", c.number)
                )),
                Some(c) => {
                    self.dialog = Some(Dialog::Check {
                        card: Box::new(c.clone()),
                        sel: 0,
                    })
                }
                None => self.error(t!("고른 카드가 없습니다.").into()),
            },
            KeyCode::Char('s') => match self.selected_card().map(|c| c.number) {
                Some(number) => {
                    if !self.spawn(Job::Action, move |api| {
                        Msg::Opened(action::open_session(api, number))
                    }) {
                        self.error(t!("앞선 요청을 처리하는 중입니다.").into());
                    } else {
                        self.info(t!(
                            "카드 {no}의 세션을 여는 중입니다.",
                            no = format!("{number:03}")
                        ));
                    }
                }
                None => self.error(t!("고른 카드가 없습니다.").into()),
            },
            _ => {}
        }
    }

    fn on_session_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('i') | KeyCode::Enter => {
                if self.session_node.is_some() {
                    self.typing = true;
                } else {
                    self.error(t!("노드를 먼저 고르십시오(1: 트리에서 Enter).").into());
                }
            }
            KeyCode::Char('x') => self.interrupt(),
            KeyCode::Up | KeyCode::Char('k') => {
                self.response_scroll = self.response_scroll.saturating_sub(1)
            }
            KeyCode::Down | KeyCode::Char('j') => self.response_scroll += 1,
            KeyCode::PageUp => self.response_scroll = self.response_scroll.saturating_sub(10),
            KeyCode::PageDown => self.response_scroll += 10,
            KeyCode::Home => self.response_scroll = 0,
            KeyCode::Esc => self.screen = Screen::Tree,
            _ => {}
        }
    }

    fn on_report_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.report_scroll = self.report_scroll.saturating_sub(1)
            }
            KeyCode::Down | KeyCode::Char('j') => self.report_scroll += 1,
            KeyCode::PageUp => self.report_scroll = self.report_scroll.saturating_sub(10),
            KeyCode::PageDown => self.report_scroll += 10,
            KeyCode::Home => self.report_scroll = 0,
            _ => {}
        }
    }

    fn interrupt(&mut self) {
        let Some(node) = self.session_node else {
            return self.error(t!("노드를 먼저 고르십시오.").into());
        };
        if !self.is_running(node)
            && self
                .session
                .as_ref()
                .is_none_or(|s| s.info.running_pid.is_none())
        {
            return self.error(t!("노드 {node}에 진행 중인 턴이 없습니다.", node = node));
        }
        let turn = self.sending.get(&node).copied();
        if self.spawn(Job::Interrupt(node), move |api| {
            Msg::Interrupted(node, turn, action::interrupt(api, node))
        }) {
            self.info(t!(
                "노드 {node}에 중단 요청을 보내는 중입니다.",
                node = node
            ));
        }
    }

    fn on_typing_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => self.typing = false,
            KeyCode::Enter if self.message_pasted && !self.message.is_blank() => {
                self.dialog = Some(Dialog::ConfirmPasteSend);
            }
            KeyCode::Enter => self.send_message(),
            _ => {
                edit(&mut self.message, key);
                if self.message.is_blank() {
                    self.message_pasted = false;
                }
            }
        }
    }

    fn send_message(&mut self) {
        let Some(node) = self.session_node else {
            return;
        };
        if self.message.is_blank() {
            return self.error(t!("보낼 메시지가 없습니다.").into());
        }
        if self.sending.contains_key(&node) {
            return self.error(t!(
                "노드 {node}에 보낸 메시지의 턴이 아직 진행 중입니다. 끝나거나 중단(x)한 뒤 보내십시오.",
                node = node
            ));
        }
        let text = self.message.text();
        let options = self.options.clone();
        if self.spawn(Job::Send(node), move |api| {
            Msg::Sent(node, action::send(api, node, &text, &options))
        }) {
            self.sent_turns += 1;
            self.sending.insert(node, self.sent_turns);
            self.message.clear();
            self.message_pasted = false;
            self.typing = false;
            self.response_scroll = 0;
            self.info(t!(
                "노드 {node}에 보냈습니다. 턴이 끝나면 응답이 나옵니다(x: 중단).",
                node = node
            ));
        }
    }

    fn on_dialog_key(&mut self, key: KeyEvent) {
        let Some(dialog) = self.dialog.take() else {
            return;
        };
        self.dialog = match dialog {
            Dialog::ConfirmQuit => match key.code {
                KeyCode::Char('y' | 'Y') => {
                    self.quit = true;
                    None
                }
                KeyCode::Char('n' | 'N') | KeyCode::Esc => None,
                _ => Some(Dialog::ConfirmQuit),
            },
            Dialog::ConfirmPasteSend => {
                if is_yes(&key) {
                    self.send_message();
                }
                None
            }
            Dialog::ConfirmHr => {
                if is_yes(&key) {
                    if self.hr_job(true) {
                        self.hr_planning = true;
                        self.info(t!("두리의 세션에서 다시 계획하는 중입니다.").into());
                    } else {
                        self.error(
                            t!("인력계획 요청이 아직 진행 중입니다. 끝난 뒤 다시 H를 누르십시오.")
                                .into(),
                        );
                    }
                }
                None
            }
            Dialog::NewCard {
                mut fields,
                mut focus,
                mut conditions,
            } => match key.code {
                KeyCode::Esc => None,
                KeyCode::Tab | KeyCode::Down => {
                    focus = (focus + 1) % 3;
                    Some(Dialog::NewCard {
                        fields,
                        focus,
                        conditions,
                    })
                }
                KeyCode::BackTab | KeyCode::Up => {
                    focus = (focus + 2) % 3;
                    Some(Dialog::NewCard {
                        fields,
                        focus,
                        conditions,
                    })
                }
                KeyCode::Enter if focus < 2 => {
                    focus += 1;
                    Some(Dialog::NewCard {
                        fields,
                        focus,
                        conditions,
                    })
                }
                KeyCode::Enter if focus == 2 && !fields[2].input.is_blank() => {
                    conditions.push(fields[2].input.text().trim().to_string());
                    fields[2].input.clear();
                    Some(Dialog::NewCard {
                        fields,
                        focus,
                        conditions,
                    })
                }
                KeyCode::Enter if focus == 2 => {
                    let title = fields[0].input.text();
                    let service = fields[1].input.text();
                    let conds = conditions.clone();
                    if self.spawn(Job::Action, move |api| {
                        Msg::Changed(action::create_card(api, &title, &service, &conds))
                    }) {
                        self.info(t!("카드를 만드는 중입니다.").into());
                        None
                    } else {
                        self.error(t!("앞선 요청을 처리하는 중입니다.").into());
                        Some(Dialog::NewCard {
                            fields,
                            focus,
                            conditions,
                        })
                    }
                }
                _ => {
                    edit(&mut fields[focus].input, key);
                    Some(Dialog::NewCard {
                        fields,
                        focus,
                        conditions,
                    })
                }
            },
            Dialog::MoveChoose { card, mut sel } => match key.code {
                KeyCode::Esc => None,
                KeyCode::Up | KeyCode::Char('k') => {
                    sel = sel.saturating_sub(1);
                    Some(Dialog::MoveChoose { card, sel })
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    sel = (sel + 1).min(STATES.len() - 1);
                    Some(Dialog::MoveChoose { card, sel })
                }
                KeyCode::Enter => {
                    let to = STATES[sel];
                    let fields = move_fields(to);
                    if fields.is_empty() {
                        self.submit_move(&card, to, &[]);
                        None
                    } else {
                        Some(Dialog::MoveFields {
                            card,
                            to,
                            fields,
                            focus: 0,
                        })
                    }
                }
                _ => Some(Dialog::MoveChoose { card, sel }),
            },
            Dialog::MoveFields {
                card,
                to,
                mut fields,
                mut focus,
            } => match key.code {
                KeyCode::Esc => None,
                KeyCode::Tab | KeyCode::Down => {
                    focus = (focus + 1) % fields.len();
                    Some(Dialog::MoveFields {
                        card,
                        to,
                        fields,
                        focus,
                    })
                }
                KeyCode::BackTab | KeyCode::Up => {
                    focus = (focus + fields.len() - 1) % fields.len();
                    Some(Dialog::MoveFields {
                        card,
                        to,
                        fields,
                        focus,
                    })
                }
                KeyCode::Enter if focus + 1 < fields.len() => {
                    focus += 1;
                    Some(Dialog::MoveFields {
                        card,
                        to,
                        fields,
                        focus,
                    })
                }
                KeyCode::Enter => {
                    if self.submit_move(&card, to, &fields) {
                        None
                    } else {
                        Some(Dialog::MoveFields {
                            card,
                            to,
                            fields,
                            focus,
                        })
                    }
                }
                _ => {
                    edit(&mut fields[focus].1.input, key);
                    Some(Dialog::MoveFields {
                        card,
                        to,
                        fields,
                        focus,
                    })
                }
            },
            Dialog::Check { card, mut sel } => match key.code {
                KeyCode::Esc => None,
                KeyCode::Up | KeyCode::Char('k') => {
                    sel = sel.saturating_sub(1);
                    Some(Dialog::Check { card, sel })
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    sel = (sel + 1).min(card.conditions.len().saturating_sub(1));
                    Some(Dialog::Check { card, sel })
                }
                KeyCode::Enter | KeyCode::Char(' ') => {
                    let number = card.number;
                    let undo = card.conditions.get(sel).is_some_and(|c| c.checked);
                    let index = sel + 1;
                    if self.spawn(Job::Action, move |api| {
                        Msg::Changed(action::check(api, number, index, undo))
                    }) {
                        self.info(t!(
                            "카드 {no}의 완료 조건 {index}을(를) 바꾸는 중입니다.",
                            no = format!("{number:03}"),
                            index = index
                        ));
                        None
                    } else {
                        self.error(t!("앞선 요청을 처리하는 중입니다.").into());
                        Some(Dialog::Check { card, sel })
                    }
                }
                _ => Some(Dialog::Check { card, sel }),
            },
        };
    }

    fn submit_move(&mut self, card: &Card, to: State, fields: &[(Arg, Field)]) -> bool {
        let get = |a: Arg| {
            fields
                .iter()
                .find(|(x, _)| *x == a)
                .map(|(_, f)| f.input.text())
                .unwrap_or_default()
        };
        let (by, waiting, reason) = (get(Arg::By), get(Arg::Waiting), get(Arg::Reason));
        let number = card.number;
        let to_s = to.as_str();
        if self.spawn(Job::Action, move |api| {
            Msg::Changed(action::move_card(api, number, to_s, &by, &waiting, &reason))
        }) {
            self.info(t!(
                "카드 {no}을(를) {to}(으)로 옮기는 중입니다.",
                no = format!("{number:03}"),
                to = state_name(to)
            ));
            true
        } else {
            self.error(t!("앞선 요청을 처리하는 중입니다.").into());
            false
        }
    }
}

pub fn is_texty(k: &KeyEvent) -> bool {
    !k.modifiers.contains(KeyModifiers::CONTROL)
        && matches!(k.code, KeyCode::Char(_) | KeyCode::Enter | KeyCode::Tab)
}

pub fn is_yes(key: &KeyEvent) -> bool {
    matches!(key.code, KeyCode::Char('y' | 'Y' | 'ㅛ'))
        && (key.modifiers - KeyModifiers::SHIFT).is_empty()
}

pub fn is_ime_shape(keys: &[KeyEvent]) -> bool {
    let plain = |k: &KeyEvent| (k.modifiers - KeyModifiers::SHIFT).is_empty();
    match keys {
        [c, end] => {
            matches!(c.code, KeyCode::Char(ch) if !ch.is_whitespace())
                && plain(c)
                && matches!(end.code, KeyCode::Enter | KeyCode::Tab | KeyCode::Char(' '))
                && plain(end)
        }
        _ => false,
    }
}

pub fn is_paste(keys: &[KeyEvent]) -> bool {
    let chars: Vec<char> = keys
        .iter()
        .filter(|k| is_texty(k))
        .filter_map(|k| match k.code {
            KeyCode::Char(c) if !c.is_whitespace() => Some(c),
            _ => None,
        })
        .collect();
    let same_key_repeated = keys.iter().all(|k| k.code == keys[0].code);
    let many_chars = chars.len() >= 2 && !same_key_repeated;
    let inner_enter = keys
        .iter()
        .take(keys.len().saturating_sub(1))
        .any(|k| k.code == KeyCode::Enter && is_texty(k));
    many_chars || inner_enter
}

fn edit(input: &mut Input, key: KeyEvent) {
    match key.code {
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => input.insert(c),
        KeyCode::Backspace => input.backspace(),
        KeyCode::Delete => input.delete(),
        KeyCode::Left => input.left(),
        KeyCode::Right => input.right(),
        KeyCode::Home => input.home(),
        KeyCode::End => input.end(),
        _ => {}
    }
}
