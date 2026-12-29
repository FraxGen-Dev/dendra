use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::board::{Card, State};
use crate::store::WorktreeRecord;
use crate::t;

pub const DEFAULT_DAYS: i64 = 7;

pub const FEATURE_STAGES_NOTE: &str = "기능 단계는 기계가 읽는 기록이 없어 바뀐 것을 세지 않았다. \
     단계는 서비스 소개 글에만 적혀 있고, Dendra는 아직 단계를 적지 않는다.";

pub const CANCEL_NOTE: &str =
    "기다리는 취소 요청은 기록되지 않는다. 취소는 사유와 승인자를 받아 바로 옮긴다.";

pub const UNTYPED: &str = "미분류";

// ---------------------------------------------------------------------------------------------

pub fn parse_date(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| -> Option<i64> {
        let t = &s[r];
        if t.bytes().all(|c| c.is_ascii_digit()) {
            t.parse().ok()
        } else {
            None
        }
    };
    let (y, m, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    if !(1..=12).contains(&m) || d < 1 || d > days_in_month(y, m) {
        return None;
    }
    Some(days_from_civil(y, m, d))
}

pub fn format_date(days: i64) -> String {
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn period(
    since: Option<&str>,
    until: Option<&str>,
    today: &str,
) -> Result<(String, String), String> {
    let parse = |what: &str, v: &str| {
        parse_date(v.trim()).ok_or_else(|| {
            t!(
                "{what} 날짜를 읽을 수 없습니다: '{v}'. YYYY-MM-DD 꼴의 있는 날짜여야 합니다.",
                what = what,
                v = v
            )
        })
    };
    let today = parse(t!("오늘"), today)?;
    let until = match until {
        Some(u) => parse("--until", u)?,
        None => today,
    };
    let since = match since {
        Some(s) => parse("--since", s)?,
        None => until - (DEFAULT_DAYS - 1),
    };
    if since > until {
        return Err(t!(
            "--since({v})가 --until({v2})보다 뒤입니다.",
            v = format_date(since),
            v2 = format_date(until)
        ));
    }
    Ok((format_date(since), format_date(until)))
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEvent {
    pub date: String,
    pub from: Option<State>,
    pub to: State,
    pub waiting: Option<String>,
}

pub fn parse_log_line(line: &str) -> Option<LogEvent> {
    let (date, rest) = log_date(line)?;
    let starts = |w: &str| {
        rest.get(..w.len())
            .is_some_and(|h| h.eq_ignore_ascii_case(w))
    };
    if starts("만들었다") || starts("Created") {
        return Some(LogEvent {
            date,
            from: None,
            to: State::Waiting,
            waiting: None,
        });
    }
    let body = if starts("상태") {
        &rest["상태".len()..]
    } else if starts("Status") {
        &rest["Status".len()..]
    } else {
        return None;
    }
    .trim_start();
    let (from, after) = body.split_once('→').or_else(|| body.split_once("->"))?;
    let from = State::parse(from.trim())?;
    let after = after.trim_start();
    let word_end = after
        .find(|c: char| c.is_whitespace() || c == '.' || c == '(' || c == ',')
        .unwrap_or(after.len());
    let to = State::parse(&after[..word_end])?;
    let waiting = if to == State::Blocked {
        crate::board::after_waiting_mark(after).map(|w| {
            w.trim()
                .strip_suffix('.')
                .unwrap_or(w.trim())
                .trim()
                .to_string()
        })
    } else {
        None
    };
    Some(LogEvent {
        date,
        from: Some(from),
        to,
        waiting: waiting.filter(|w| !w.is_empty()),
    })
}

pub fn log_events(log: &[String]) -> Vec<LogEvent> {
    let mut out = Vec::new();
    let mut fence: Option<&str> = None;
    for l in log {
        let t = l.trim_start();
        let mark = ["```", "~~~"].into_iter().find(|m| t.starts_with(m));
        match (fence, mark) {
            (None, Some(m)) => {
                fence = Some(m);
                continue;
            }
            (Some(f), Some(m)) if f == m => {
                fence = None;
                continue;
            }
            (Some(_), _) => continue,
            (None, None) => {}
        }
        if is_indented(l) {
            continue;
        }
        if let Some(e) = parse_log_line(l) {
            out.push(e);
        }
    }
    out
}

fn is_indented(line: &str) -> bool {
    line.starts_with('\t') || line.starts_with("  ")
}

fn log_date(line: &str) -> Option<(String, &str)> {
    let t = line.trim_start();
    let t = t.strip_prefix(['-', '*', '+'])?.trim_start();
    let date = t.get(..10)?;
    parse_date(date)?;
    let rest = t[10..].trim_start();
    let rest = rest.strip_prefix([':', '：'])?.trim_start();
    Some((date.to_string(), rest))
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardRef {
    pub number: u32,
    pub title: String,
    pub file: String,
    pub service: Option<String>,
    pub feature: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockedCard {
    pub card: CardRef,
    pub waiting: Option<String>,
    pub since: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewCard {
    pub card: CardRef,
    pub workers: Vec<String>,
    pub since: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptWorktree {
    pub card: CardRef,
    pub state: State,
    pub path: String,
    pub branch: String,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decisions {
    pub blocked: Vec<BlockedCard>,
    pub review: Vec<ReviewCard>,
    pub kept_worktrees: Vec<KeptWorktree>,
    pub file_problems: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateCounts {
    pub waiting: u32,
    pub doing: u32,
    pub review: u32,
    pub blocked: u32,
    pub done: u32,
    pub cancelled: u32,
    pub ended: u32,
    pub unknown: u32,
}

impl StateCounts {
    fn add(&mut self, s: Option<State>) {
        let slot = match s {
            Some(State::Waiting) => &mut self.waiting,
            Some(State::Doing) => &mut self.doing,
            Some(State::Review) => &mut self.review,
            Some(State::Blocked) => &mut self.blocked,
            Some(State::Done) => &mut self.done,
            Some(State::Cancelled) => &mut self.cancelled,
            Some(State::Ended) => &mut self.ended,
            None => &mut self.unknown,
        };
        *slot += 1;
    }

    pub fn get(&self, s: State) -> u32 {
        match s {
            State::Waiting => self.waiting,
            State::Doing => self.doing,
            State::Review => self.review,
            State::Blocked => self.blocked,
            State::Done => self.done,
            State::Cancelled => self.cancelled,
            State::Ended => self.ended,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moved {
    pub number: u32,
    pub title: String,
    pub file: String,
    pub date: String,
    pub from: Option<State>,
    pub to: State,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unlogged {
    pub number: u32,
    pub title: String,
    pub file: String,
    pub logged: State,
    pub state: State,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceProgress {
    pub service: Option<String>,
    pub cards: u32,
    pub counts: StateCounts,
    pub conditions_passed: u32,
    #[serde(default)]
    pub conditions_passed_cancelled_ended: u32,
    pub moved_cards: u32,
    pub moves: Vec<Moved>,
    pub unlogged: Vec<Unlogged>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    pub requests: u32,
    pub no_usage: u32,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_creation_tokens: i64,
    pub cache_read_tokens: i64,
    pub tokens: i64,
    pub cost_usd: f64,
    #[serde(default)]
    pub no_cost: u32,
    #[serde(default)]
    pub cost_guessed: u32,
    #[serde(default)]
    pub cost_unread: u32,
}

impl Usage {
    fn add(&mut self, r: &LedgerUse) {
        self.requests += 1;
        if r.started && r.cost_usd.is_none() {
            self.no_cost += 1;
        }
        if r.cost_guessed {
            self.cost_guessed += 1;
        }
        if r.cost_unread {
            self.cost_unread += 1;
        }
        match (
            r.input_tokens,
            r.output_tokens,
            r.cache_creation_tokens,
            r.cache_read_tokens,
        ) {
            (None, None, None, None) => self.no_usage += 1,
            (i, o, cw, cr) => {
                let (i, o, cw, cr) = (
                    i.unwrap_or(0),
                    o.unwrap_or(0),
                    cw.unwrap_or(0),
                    cr.unwrap_or(0),
                );
                self.input_tokens += i;
                self.output_tokens += o;
                self.cache_creation_tokens += cw;
                self.cache_read_tokens += cr;
                self.tokens += i + o + cw + cr;
            }
        }
        self.cost_usd += r.cost_usd.unwrap_or(0.0);
    }

    fn cost_text(&self) -> String {
        let sum = format!("{:.4}", self.cost_usd);
        let text = match self.no_cost {
            0 => format!("${sum}"),
            n if self.cost_usd == 0.0 => t!("알 수 없음(요청 {n}건)", n = n),
            n => t!("${sum}와 알 수 없는 요청 {n}건", sum = sum, n = n),
        };
        let text = match self.cost_guessed {
            0 => text,
            n => t!(
                "{text}(그 가운데 옛 기록 {n}건은 세션 누계에서 어림한 값)",
                text = text,
                n = n
            ),
        };
        match self.cost_unread {
            0 => text,
            n => t!(
                "{text}(앞선 비용을 읽지 못한 {n}건은 세션 누계 그대로)",
                text = text,
                n = n
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TypeUsage {
    pub request_type: Option<String>,
    pub label: String,
    pub usage: Usage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CostGroup {
    Service,
    NoService,
    NoCard,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ServiceUsage {
    pub group: CostGroup,
    pub service: Option<String>,
    pub label: String,
    pub usage: Usage,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cost {
    pub total: Usage,
    pub by_type: Vec<TypeUsage>,
    pub by_service: Vec<ServiceUsage>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub since: String,
    pub until: String,
    pub service: Option<String>,
    pub decisions: Decisions,
    pub services: Vec<ServiceProgress>,
    pub feature_stages: String,
    pub skill_candidates: Vec<String>,
    pub cost: Cost,
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct LedgerUse {
    pub id: i64,
    pub node_id: i64,
    pub started: bool,
    pub request_type: Option<String>,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub cache_creation_tokens: Option<i64>,
    pub cache_read_tokens: Option<i64>,
    pub cost_usd: Option<f64>,
    pub cost_guessed: bool,
    pub cost_unread: bool,
}

pub struct Inputs {
    pub since: String,
    pub until: String,
    pub service: Option<String>,
    pub cards: Vec<Card>,
    pub problems: Vec<String>,
    pub worktrees: Vec<WorktreeRecord>,
    pub parents: HashMap<i64, Option<i64>>,
    pub ledger: Vec<LedgerUse>,
}

fn card_ref(c: &Card) -> CardRef {
    CardRef {
        number: c.number,
        title: c.title.clone(),
        file: c.file.clone(),
        service: c.service.clone(),
        feature: c.feature.clone(),
    }
}

pub fn build(inp: Inputs) -> Report {
    let in_period = |d: &str| d >= inp.since.as_str() && d <= inp.until.as_str();
    let wanted = |c: &Card| {
        inp.service
            .as_deref()
            .is_none_or(|s| c.service.as_deref() == Some(s))
    };

    let mut decisions = Decisions {
        blocked: Vec::new(),
        review: Vec::new(),
        kept_worktrees: Vec::new(),
        file_problems: inp.problems.clone(),
    };
    for c in inp.cards.iter().filter(|c| wanted(c)) {
        let events = log_events(&c.log);
        let last_to = |s: State| events.iter().rev().find(|e| e.to == s && e.from.is_some());
        match c.state {
            Some(State::Blocked) => {
                let e = last_to(State::Blocked);
                decisions.blocked.push(BlockedCard {
                    card: card_ref(c),
                    waiting: e.and_then(|e| e.waiting.clone()),
                    since: e.map(|e| e.date.clone()),
                });
            }
            Some(State::Review) => decisions.review.push(ReviewCard {
                card: card_ref(c),
                workers: c.workers.clone(),
                since: last_to(State::Review).map(|e| e.date.clone()),
            }),
            Some(_) => {}
            None => {
                let missing = t!("상태 줄(`- 상태: 대기`)이 없습니다.");
                let unknown = t!(
                    "상태를 알 수 없습니다: '{state}'. 대기, 진행, 검토, 막힘, 완료, 취소, 종료 중 하나여야 합니다.",
                    state = c.state_text
                );
                let why = c
                    .warnings
                    .iter()
                    .find(|w| **w == missing || **w == unknown)
                    .cloned()
                    .unwrap_or_else(|| {
                        t!("상태를 알 수 없습니다: '{state}'", state = c.state_text)
                    });
                decisions.file_problems.push(format!(
                    "{}({}): {why}",
                    t!("카드 {num}", num = format!("{:03}", c.number)),
                    c.file
                ));
            }
        }
        if let (Some(state), Some(node)) = (c.state, c.node_id)
            && state.is_closed()
            && let Some(w) = inp.worktrees.iter().find(|w| w.node_id == node)
        {
            decisions.kept_worktrees.push(KeptWorktree {
                card: card_ref(c),
                state,
                path: w.path.clone(),
                branch: w.branch.clone(),
                note: c
                    .log
                    .iter()
                    .rev()
                    .find(|l| l.contains("worktree"))
                    .map(|l| l.trim_start_matches(['-', '*', '+', ' ']).to_string()),
            });
        }
    }

    let mut groups: BTreeMap<(bool, String), ServiceProgress> = BTreeMap::new();
    for c in inp.cards.iter().filter(|c| wanted(c)) {
        let key = match &c.service {
            Some(s) => (false, s.clone()),
            None => (true, String::new()),
        };
        let g = groups.entry(key).or_insert_with(|| ServiceProgress {
            service: c.service.clone(),
            cards: 0,
            counts: StateCounts::default(),
            conditions_passed: 0,
            conditions_passed_cancelled_ended: 0,
            moved_cards: 0,
            moves: Vec::new(),
            unlogged: Vec::new(),
        });
        g.cards += 1;
        g.counts.add(c.state);
        if !c.conditions.is_empty() && c.conditions.iter().all(|k| k.checked) {
            match c.state {
                Some(State::Cancelled | State::Ended) => g.conditions_passed_cancelled_ended += 1,
                Some(_) => g.conditions_passed += 1,
                None => {}
            }
        }
        let events = log_events(&c.log);
        let mut moved = false;
        for e in events.iter().filter(|e| in_period(&e.date)) {
            moved = true;
            g.moves.push(Moved {
                number: c.number,
                title: c.title.clone(),
                file: c.file.clone(),
                date: e.date.clone(),
                from: e.from,
                to: e.to,
            });
        }
        if moved {
            g.moved_cards += 1;
        }
        if let (Some(state), Some(last)) = (c.state, events.last())
            && last.to != state
        {
            g.unlogged.push(Unlogged {
                number: c.number,
                title: c.title.clone(),
                file: c.file.clone(),
                logged: last.to,
                state,
            });
        }
    }
    let mut services: Vec<ServiceProgress> = groups.into_values().collect();
    for g in &mut services {
        g.moves
            .sort_by(|a, b| (&a.date, a.number, &a.file).cmp(&(&b.date, b.number, &b.file)));
    }

    let mut card_of_node: HashMap<i64, &Card> = HashMap::new();
    for c in &inp.cards {
        if let Some(n) = c.node_id {
            card_of_node.entry(n).or_insert(c);
        }
    }
    let find_card = |node: i64| -> Option<&Card> {
        let mut cur = Some(node);
        let mut seen = Vec::new();
        while let Some(id) = cur {
            if seen.contains(&id) {
                return None;
            }
            seen.push(id);
            if let Some(c) = card_of_node.get(&id) {
                return Some(c);
            }
            cur = inp.parents.get(&id).copied().flatten();
        }
        None
    };
    let mut total = Usage::default();
    let mut by_type: BTreeMap<Option<String>, Usage> = BTreeMap::new();
    let mut by_service: BTreeMap<(u8, String), (CostGroup, Option<String>, Usage)> =
        BTreeMap::new();
    for r in &inp.ledger {
        let card = find_card(r.node_id);
        let (group, service) = match card {
            Some(c) => match &c.service {
                Some(s) => (CostGroup::Service, Some(s.clone())),
                None => (CostGroup::NoService, None),
            },
            None => (CostGroup::NoCard, None),
        };
        if let Some(want) = &inp.service
            && service.as_ref() != Some(want)
        {
            continue;
        }
        total.add(r);
        by_type.entry(r.request_type.clone()).or_default().add(r);
        let key = match group {
            CostGroup::Service => (0, service.clone().unwrap_or_default()),
            CostGroup::NoService => (1, String::new()),
            CostGroup::NoCard => (2, String::new()),
        };
        by_service
            .entry(key)
            .or_insert_with(|| (group, service.clone(), Usage::default()))
            .2
            .add(r);
    }
    let mut by_type: Vec<TypeUsage> = by_type
        .into_iter()
        .map(|(t, usage)| TypeUsage {
            label: t.clone().unwrap_or_else(|| t!("미분류").to_string()),
            request_type: t,
            usage,
        })
        .collect();
    by_type.sort_by(|a, b| {
        b.usage
            .requests
            .cmp(&a.usage.requests)
            .then(a.request_type.is_none().cmp(&b.request_type.is_none()))
            .then(a.label.cmp(&b.label))
    });
    let by_service = by_service
        .into_values()
        .map(|(group, service, usage)| ServiceUsage {
            label: match group {
                CostGroup::Service => service.clone().unwrap_or_default(),
                CostGroup::NoService => t!("(서비스 없는 카드)").into(),
                CostGroup::NoCard => t!("(카드에 잇지 못한 요청)").into(),
            },
            group,
            service,
            usage,
        })
        .collect();

    Report {
        since: inp.since.clone(),
        until: inp.until.clone(),
        service: inp.service.clone(),
        decisions,
        services,
        feature_stages: t!(
            "기능 단계는 기계가 읽는 기록이 없어 바뀐 것을 세지 않았다. \
             단계는 서비스 소개 글에만 적혀 있고, Dendra는 아직 단계를 적지 않는다."
        )
        .into(),
        skill_candidates: Vec::new(),
        cost: Cost {
            total,
            by_type,
            by_service,
        },
    }
}

// ---------------------------------------------------------------------------------------------

fn scope_of(c: &CardRef) -> String {
    match (&c.service, &c.feature) {
        (Some(s), Some(f)) => format!(" [{s} / {f}]"),
        (Some(s), None) => format!(" [{s}]"),
        _ => String::new(),
    }
}

fn usage_line(u: &Usage) -> String {
    t!(
        "요청 {requests}건, 토큰 {tokens}, 비용 {cost}",
        requests = u.requests,
        tokens = u.tokens,
        cost = u.cost_text()
    )
}

impl Report {
    pub fn to_text(&self) -> String {
        let mut o = String::new();
        let mut line = |s: String| {
            o.push_str(&s);
            o.push('\n');
        };
        let scope = match &self.service {
            Some(s) => t!("서비스 {s}", s = s),
            None => t!("모든 서비스").into(),
        };
        line(t!(
            "진척 보고: {since} ~ {until} ({scope})",
            since = self.since,
            until = self.until,
            scope = scope
        ));
        line(t!("보드의 카드 파일과 작업 대장에서 셌다. 세션에 묻지 않았다.").into());

        // 1.
        let d = &self.decisions;
        line(String::new());
        line(t!("1. 사람의 결정이 필요한 것").into());
        line(t!("- 막힌 카드 {v}개", v = d.blocked.len()));
        for b in &d.blocked {
            line(t!(
                "  - {number} {title}{scope}: 기다림 {waiting}{since}",
                number = format!("{:03}", b.card.number),
                title = b.card.title,
                scope = scope_of(&b.card),
                waiting = b.waiting.as_deref().unwrap_or(t!("(기록 없음)")),
                since = b
                    .since
                    .as_deref()
                    .map(|s| t!(" ({s}부터)", s = s))
                    .unwrap_or_default()
            ));
        }
        line(t!(
            "- 확인을 기다리는 검토 카드 {v}개 (작업하지 않은 쪽이 확인한다)",
            v = d.review.len()
        ));
        for r in &d.review {
            line(t!(
                "  - {number} {title}{scope}: 작업한 쪽 {workers}{since}",
                number = format!("{:03}", r.card.number),
                title = r.card.title,
                scope = scope_of(&r.card),
                workers = if r.workers.is_empty() {
                    t!("(기록 없음)").to_string()
                } else {
                    r.workers
                        .iter()
                        .map(|w| crate::board::shown_label(w))
                        .collect::<Vec<_>>()
                        .join(", ")
                },
                since = r
                    .since
                    .as_deref()
                    .map(|s| t!(" ({s}부터)", s = s))
                    .unwrap_or_default()
            ));
        }
        line(t!(
            "- 닫힌 뒤 남긴 worktree {v}개 (합치거나 버린 뒤 `dndr card cleanup <번호>`)",
            v = d.kept_worktrees.len()
        ));
        for k in &d.kept_worktrees {
            line(t!(
                "  - {number} {title}{v} ({state}): {path} 브랜치 {branch}",
                number = format!("{:03}", k.card.number),
                title = k.card.title,
                v = scope_of(&k.card),
                state = k.state.shown(),
                path = k.path,
                branch = k.branch
            ));
            if let Some(n) = &k.note {
                line(format!("    {n}"));
            }
        }
        line(t!(
            "- 취소 요청: {note}",
            note = t!(
                "기다리는 취소 요청은 기록되지 않는다. 취소는 사유와 승인자를 받아 바로 옮긴다."
            )
        ));
        line(t!("- 카드 파일 문제 {v}개", v = d.file_problems.len()));
        for p in &d.file_problems {
            line(format!("  - {p}"));
        }

        // 2.
        line(String::new());
        line(t!("2. 서비스별 움직인 카드").into());
        if self.services.is_empty() {
            line(t!("- 카드가 없다.").into());
        }
        for g in &self.services {
            let name = g.service.as_deref().unwrap_or(t!("(서비스 없음)"));
            line(format!("## {name}"));
            let c = &g.counts;
            let mut counts = t!(
                "- 카드 {cards}개: 대기 {waiting}, 진행 {doing}, 검토 {review}, 막힘 {blocked}, 완료 {done}, 취소 {cancelled}, 종료 {ended}",
                cards = g.cards,
                waiting = c.waiting,
                doing = c.doing,
                review = c.review,
                blocked = c.blocked,
                done = c.done,
                cancelled = c.cancelled,
                ended = c.ended
            );
            if c.unknown > 0 {
                counts.push_str(&t!(", 상태 모름 {unknown}", unknown = c.unknown));
            }
            line(counts);
            line(t!(
                "- 완료 조건을 모두 통과한 카드 {conditions_passed}개 (열린 카드와 완료 카드)",
                conditions_passed = g.conditions_passed
            ));
            if g.conditions_passed_cancelled_ended > 0 {
                line(t!(
                    "- 취소·종료 카드 중 완료 조건을 모두 통과한 카드 {conditions_passed_cancelled_ended}개 (위에 세지 않았다)",
                    conditions_passed_cancelled_ended = g.conditions_passed_cancelled_ended
                ));
            }
            line(t!(
                "- 기간 안에 만들었거나 상태가 바뀐 카드 {moved_cards}개 (일 {v}건)",
                moved_cards = g.moved_cards,
                v = g.moves.len()
            ));
            for m in &g.moves {
                let what = match m.from {
                    Some(f) => format!("{} → {}", f.shown(), m.to.shown()),
                    None => t!("새 카드({to})", to = m.to.shown()),
                };
                line(format!(
                    "  - {} {:03} {}: {what}",
                    m.date, m.number, m.title
                ));
            }
            if !g.unlogged.is_empty() {
                line(t!(
                    "- 기록 없이 상태가 바뀐 카드 {v}개 (손으로 고친 것으로 보인다. 위의 일에 세지 않았다)",
                    v = g.unlogged.len()
                ));
                for u in &g.unlogged {
                    line(t!(
                        "  - {number} {title}: 기록의 마지막 상태 {logged}, 카드의 상태 {state}",
                        number = format!("{:03}", u.number),
                        title = u.title,
                        logged = u.logged.shown(),
                        state = u.state.shown()
                    ));
                }
            }
        }
        line(t!(
            "- 기능 단계: {feature_stages}",
            feature_stages = self.feature_stages
        ));

        // 3.
        line(String::new());
        line(t!("3. 비용").into());
        let t = &self.cost.total;
        line(t!(
            "- 요청 {requests}건 (토큰 기록 없는 요청 {no_usage}건)",
            requests = t.requests,
            no_usage = t.no_usage
        ));
        line(t!(
            "- 토큰 {tokens}: 입력 {input_tokens}, 출력 {output_tokens}, 캐시 쓰기 {cache_creation_tokens}, 캐시 읽기 {cache_read_tokens}",
            tokens = t.tokens,
            input_tokens = t.input_tokens,
            output_tokens = t.output_tokens,
            cache_creation_tokens = t.cache_creation_tokens,
            cache_read_tokens = t.cache_read_tokens
        ));
        line(t!("- 비용 {cost}", cost = t.cost_text()));
        line(t!("- 유형별").into());
        for u in &self.cost.by_type {
            line(format!("  - {}: {}", u.label, usage_line(&u.usage)));
        }
        line(t!("- 서비스별 (카드 노드와 그 fork로 이은 것)").into());
        for u in &self.cost.by_service {
            line(format!("  - {}: {}", u.label, usage_line(&u.usage)));
        }
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Condition;

    #[test]
    fn 토큰을_모르는_턴도_비용을_모른다고_보인다() {
        let row = |started| LedgerUse {
            id: 1,
            node_id: 1,
            started,
            request_type: None,
            input_tokens: None,
            output_tokens: None,
            cache_creation_tokens: None,
            cache_read_tokens: None,
            cost_usd: None,
            cost_guessed: false,
            cost_unread: false,
        };
        let mut u = Usage::default();
        u.add(&row(false));
        assert_eq!((u.no_usage, u.no_cost), (1, 0));
        assert_eq!(u.cost_text(), "$0.0000");
        u.add(&row(true));
        assert_eq!((u.no_usage, u.no_cost), (2, 1));
        assert!(!u.cost_text().contains('$'), "{}", u.cost_text());
    }

    #[test]
    fn 날짜를_일수로_오가고_없는_날짜는_거절한다() {
        assert_eq!(parse_date("1970-01-01"), Some(0));
        for d in [
            "2026-12-13",
            "2024-02-29",
            "2000-02-29",
            "1999-12-31",
            "2027-01-01",
        ] {
            assert_eq!(format_date(parse_date(d).unwrap()), d);
        }
        for bad in [
            "2026-02-29",
            "1900-02-29",
            "2026-13-01",
            "2026-00-10",
            "2026-04-31",
            "2026-1-01",
            "2026/12/13",
            "2026-12-1x",
            "",
        ] {
            assert_eq!(parse_date(bad), None, "{bad}");
        }
        assert_eq!(
            parse_date("2027-01-01").unwrap() - parse_date("2026-12-31").unwrap(),
            1
        );
    }

    #[test]
    fn 기간은_오늘까지_칠일이_기본이다() {
        let p = |s: Option<&str>, u: Option<&str>| period(s, u, "2026-12-13");
        assert_eq!(
            p(None, None).unwrap(),
            ("2026-12-07".into(), "2026-12-13".into())
        );
        assert_eq!(
            p(Some("2026-11-30"), None).unwrap(),
            ("2026-11-30".into(), "2026-12-13".into())
        );
        assert_eq!(
            p(None, Some("2026-03-02")).unwrap(),
            ("2026-02-24".into(), "2026-03-02".into())
        );
        assert_eq!(
            p(Some("2026-12-13"), Some("2026-12-13")).unwrap(),
            ("2026-12-13".into(), "2026-12-13".into())
        );
        assert!(p(Some("2026-12-14"), Some("2026-12-13")).is_err());
        assert!(p(Some("2026-02-30"), None).unwrap_err().contains("--since"));
        assert!(p(None, Some("어제")).unwrap_err().contains("--until"));
    }

    #[test]
    fn 기록_줄에서_만들기와_상태_이동과_기다림을_읽는다() {
        let e = parse_log_line("- 2026-12-13: 만들었다. 요청자 김.").unwrap();
        assert_eq!(
            (e.from, e.to, e.date.as_str()),
            (None, State::Waiting, "2026-12-13")
        );
        let e = parse_log_line("- 2026-12-13: 상태 대기 → 진행. 작업한 쪽 노드 3.").unwrap();
        assert_eq!((e.from, e.to), (Some(State::Waiting), State::Doing));
        let e = parse_log_line(
            "- 2026-12-12: 상태 진행 → 막힘. 옮긴 쪽 노드 2. 사유: 급함. 기다림: 김 대표의 API 키.",
        )
        .unwrap();
        assert_eq!(e.to, State::Blocked);
        assert_eq!(e.waiting.as_deref(), Some("김 대표의 API 키"));
        let e = parse_log_line(
            "- 2026-12-12: 상태 진행 → 막힘. 기다림: 법무 검토. 옮긴 쪽 확인과. 사유: 메모까지.",
        )
        .unwrap();
        assert_eq!(
            e.waiting.as_deref(),
            Some("법무 검토. 옮긴 쪽 확인과. 사유: 메모까지")
        );
        let e = parse_log_line(
            "- 2026-12-12: 상태 진행 → 막힘. 기다림: 김 대표의 API 키. 옮긴 쪽 노드 2.",
        )
        .unwrap();
        assert_eq!(
            e.waiting.as_deref(),
            Some("김 대표의 API 키. 옮긴 쪽 노드 2")
        );
        let e = parse_log_line(
            "- 2026-12-12: 상태 막힘 → 종료. 서비스 결제의 종료를 따랐다. 원래 상태 막힘.",
        )
        .unwrap();
        assert_eq!((e.from, e.to), (Some(State::Blocked), State::Ended));
        let e = parse_log_line("* 2026-01-05： 상태 검토->완료 (손으로)").unwrap();
        assert_eq!((e.from, e.to), (Some(State::Review), State::Done));
        for l in [
            "- 2026-12-13: 완료 조건 1 체크: 무엇",
            "- 2026-12-13: worktree를 지웠다: C:\\x.",
            "- 2026-02-30: 상태 대기 → 진행.",
            "- 어제: 상태 대기 → 진행.",
            "- 2026-12-13 상태 대기 → 진행.",
            "- 2026-12-13: 상태 대기 → 어딘가.",
            "그냥 글",
        ] {
            assert_eq!(parse_log_line(l), None, "{l}");
        }
    }

    #[test]
    fn 기록의_코드_블록과_들여_쓴_하위_글머리는_일로_세지_않는다() {
        let log: Vec<String> = [
            "- 2026-12-10: 만들었다.",
            "- 2026-12-11: 상태 대기 → 진행.",
            "  - 2026-12-11: 상태 진행 → 완료. (예시로 든 하위 글머리)",
            "\t- 2026-12-11: 상태 진행 → 취소.",
            "```text",
            "- 2026-12-12: 상태 진행 → 검토.",
            "~~~",
            "- 2026-12-12: 상태 진행 → 막힘. 기다림: 코드 블록 안(~~~는 닫지 않는다)",
            "```",
            "~~~",
            "- 2026-12-12: 상태 진행 → 취소. 물결 코드 블록 안",
            "~~~",
            " - 2026-12-13: 상태 진행 → 검토. 빈칸 한 칸은 맨 위 글머리다.",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let got: Vec<(Option<State>, State)> =
            log_events(&log).iter().map(|e| (e.from, e.to)).collect();
        assert_eq!(
            got,
            [
                (None, State::Waiting),
                (Some(State::Waiting), State::Doing),
                (Some(State::Doing), State::Review),
            ]
        );
        let mut c = card(1, Some("결제"), Some(State::Review), &[]);
        c.log = log;
        let r = build(Inputs {
            since: "2026-12-07".into(),
            until: "2026-12-13".into(),
            service: None,
            cards: vec![c],
            problems: Vec::new(),
            worktrees: Vec::new(),
            parents: HashMap::new(),
            ledger: Vec::new(),
        });
        assert!(r.services[0].unlogged.is_empty(), "{:?}", r.services[0]);
        assert_eq!(r.services[0].moves.len(), 3);
    }

    #[test]
    fn 완료_조건_통과는_열린_카드와_완료_카드만_세고_취소_종료는_따로_센다() {
        let passed = |n: u32, state: Option<State>| {
            let mut c = card(n, Some("결제"), state, &[]);
            c.conditions = vec![Condition {
                text: "가".into(),
                checked: true,
            }];
            c
        };
        let cards = vec![
            passed(1, Some(State::Doing)),
            passed(2, Some(State::Done)),
            passed(3, Some(State::Cancelled)),
            passed(4, Some(State::Ended)),
            passed(5, Some(State::Ended)),
            passed(6, None),
            passed(7, Some(State::Review)),
        ];
        let r = build(Inputs {
            since: "2026-12-07".into(),
            until: "2026-12-13".into(),
            service: None,
            cards,
            problems: Vec::new(),
            worktrees: Vec::new(),
            parents: HashMap::new(),
            ledger: Vec::new(),
        });
        let g = &r.services[0];
        assert_eq!(
            (g.conditions_passed, g.conditions_passed_cancelled_ended),
            (3, 3)
        );
        let text = r.to_text();
        assert!(
            text.contains("- 완료 조건을 모두 통과한 카드 3개 (열린 카드와 완료 카드)"),
            "{text}"
        );
        assert!(
            text.contains(
                "- 취소·종료 카드 중 완료 조건을 모두 통과한 카드 3개 (위에 세지 않았다)"
            ),
            "{text}"
        );
        let json = serde_json::to_value(&r).unwrap();
        assert_eq!(json["services"][0]["conditions_passed_cancelled_ended"], 3);
    }

    fn card(n: u32, service: Option<&str>, state: Option<State>, log: &[&str]) -> Card {
        Card {
            number: n,
            file: format!("board/cards/{n:03}-x.md"),
            title: format!("카드{n}"),
            service: service.map(str::to_string),
            feature: None,
            requester: None,
            state,
            state_text: state.map(|s| s.as_str().to_string()).unwrap_or_default(),
            role: None,
            node_id: None,
            workers: Vec::new(),
            reviewers: Vec::new(),
            conditions: Vec::new(),
            log: log.iter().map(|s| s.to_string()).collect(),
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

    #[test]
    fn 서비스별로_세고_기간_밖의_일과_다른_서비스는_빼고_비율은_없다() {
        let mut a = card(
            1,
            Some("결제"),
            Some(State::Doing),
            &["- 2026-12-01: 만들었다.", "- 2026-12-10: 상태 대기 → 진행."],
        );
        a.conditions = vec![
            Condition {
                text: "가".into(),
                checked: true,
            },
            Condition {
                text: "나".into(),
                checked: true,
            },
        ];
        a.node_id = Some(10);
        let mut b = card(
            2,
            Some("결제"),
            Some(State::Blocked),
            &[
                "- 2026-12-11: 만들었다.",
                "- 2026-12-11: 상태 대기 → 막힘. 기다림: 디자인 시안.",
            ],
        );
        b.conditions = vec![Condition {
            text: "가".into(),
            checked: false,
        }];
        let c = card(3, None, Some(State::Doing), &["- 2026-12-11: 만들었다."]);
        let d = card(4, Some("배송"), None, &[]);
        let mut e = card(5, Some("배송"), Some(State::Cancelled), &[]);
        e.node_id = Some(20);
        let inp = Inputs {
            since: "2026-12-07".into(),
            until: "2026-12-13".into(),
            service: None,
            cards: vec![a, b, c, d, e],
            problems: vec!["겹침".into()],
            worktrees: vec![WorktreeRecord {
                node_id: 20,
                service: "배송".into(),
                path: r"C:\wt".into(),
                branch: "dendra/005".into(),
                base: "refs/heads/main".into(),
                created_at: String::new(),
                git_id: None,
            }],
            parents: HashMap::from([(10, None), (11, Some(10)), (20, None), (30, None)]),
            ledger: vec![
                LedgerUse {
                    id: 1,
                    node_id: 11,
                    started: true,
                    request_type: None,
                    input_tokens: Some(1),
                    output_tokens: Some(2),
                    cache_creation_tokens: Some(3),
                    cache_read_tokens: Some(4),
                    cost_usd: Some(0.5),
                    cost_guessed: false,
                    cost_unread: false,
                },
                LedgerUse {
                    id: 2,
                    node_id: 30,
                    started: false,
                    request_type: Some("버그".into()),
                    input_tokens: None,
                    output_tokens: None,
                    cache_creation_tokens: None,
                    cache_read_tokens: None,
                    cost_usd: None,
                    cost_guessed: false,
                    cost_unread: false,
                },
            ],
        };
        let r = build(inp);
        assert_eq!(r.services.len(), 3);
        let pay = &r.services[0];
        assert_eq!(pay.service.as_deref(), Some("결제"));
        assert_eq!((pay.cards, pay.counts.doing, pay.counts.blocked), (2, 1, 1));
        assert_eq!(pay.conditions_passed, 1);
        assert_eq!(pay.moved_cards, 2);
        assert_eq!(pay.moves.len(), 3);
        assert_eq!(r.services[1].service.as_deref(), Some("배송"));
        assert_eq!(r.services[1].counts.unknown, 1);
        assert_eq!(r.services[2].service, None);
        assert_eq!(r.services[2].unlogged.len(), 1);
        assert_eq!(
            r.decisions.blocked[0].waiting.as_deref(),
            Some("디자인 시안")
        );
        assert_eq!(r.decisions.kept_worktrees.len(), 1);
        assert_eq!(r.decisions.file_problems.len(), 2);
        assert_eq!(r.cost.total.requests, 2);
        assert_eq!(r.cost.total.no_usage, 1);
        assert_eq!(r.cost.total.tokens, 10);
        assert_eq!(r.cost.by_service[0].service.as_deref(), Some("결제"));
        assert_eq!(r.cost.by_service[1].group, CostGroup::NoCard);
        let labels: Vec<&str> = r.cost.by_type.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["버그", UNTYPED]);
        let text = r.to_text();
        assert!(!text.contains('%'), "{text}");
        let json = serde_json::to_string(&r).unwrap();
        assert!(!json.contains('%'), "{json}");
        for bad in ["ratio", "percent", "rate"] {
            assert!(!json.contains(bad), "{bad}: {json}");
        }
    }
}
