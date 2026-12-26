use std::io::{self, BufRead, BufReader, Read, Write};

use serde::{Deserialize, Serialize};

use crate::adapter::TurnOptions;
use crate::board::{Card, Change};
use crate::report::Report;
use crate::store::{
    AssistantMessage, Delegation, LedgerEntry, LedgerSummary, NewNode, Node, ReadyRun, Schedule,
    ServiceRepo, Turn, TypeCount,
};
use crate::t;

pub mod agents;
pub mod ask;
pub mod curator;
pub mod hosting;
pub mod hr;
pub mod split;
pub mod team;

pub const WAIT_DEFAULT_SECS: u64 = 100;

pub const WAIT_MAX_SECS: u64 = 600;

pub const MAX_LINE: u64 = 1 << 20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    Ping,
    Limits,
    NodeAdd(NewNode),
    NodeList,
    SessionStart {
        node_id: i64,
        cwd: String,
    },
    SessionSend {
        node_id: i64,
        message: String,
        #[serde(default)]
        options: TurnOptions,
    },
    SessionInterrupt {
        node_id: i64,
    },
    SessionStop {
        node_id: i64,
    },
    SessionFork {
        node_id: i64,
        title: String,
        #[serde(default)]
        kind: Option<String>,
        #[serde(default)]
        at: Option<String>,
    },
    SessionShow {
        node_id: i64,
    },
    SessionRunning,
    TurnTools {
        #[serde(skip)]
        node: Option<i64>,
    },
    SessionWait {
        #[serde(default)]
        delegation: Option<i64>,
        #[serde(default)]
        timeout_secs: Option<u64>,
    },
    Delegations {
        #[serde(default)]
        from_node: Option<i64>,
    },
    LedgerList {
        #[serde(default)]
        node_id: Option<i64>,
        #[serde(default)]
        limit: Option<u32>,
    },
    LedgerShow {
        id: i64,
    },
    LedgerSetType {
        id: i64,
        request_type: String,
    },
    LedgerStats,
    KnowledgeConnect {
        path: String,
        #[serde(default)]
        hr_plan: Option<String>,
        #[serde(default)]
        anyway: bool,
    },
    KnowledgeShow,
    CardNew {
        title: String,
        #[serde(default)]
        service: Option<String>,
        #[serde(default)]
        feature: Option<String>,
        #[serde(default)]
        role: Option<String>,
        #[serde(default)]
        conditions: Vec<String>,
        #[serde(default)]
        requester: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        body: Option<String>,
    },
    CardList {
        #[serde(default)]
        state: Option<String>,
    },
    CardShow {
        number: u32,
    },
    CardFind {
        word: String,
    },
    FactFind {
        word: String,
    },
    Find {
        words: Vec<String>,
    },
    CardMove {
        number: u32,
        to: String,
        #[serde(default)]
        by: Option<String>,
        #[serde(default)]
        reason: Option<String>,
        #[serde(default)]
        waiting: Option<String>,
    },
    CardCheck {
        number: u32,
        index: usize,
        #[serde(default)]
        undo: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seen: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by: Option<String>,
    },
    CardNote {
        number: u32,
        text: String,
        #[serde(default)]
        by: Option<String>,
    },
    CardSession {
        number: u32,
        #[serde(default)]
        cwd: Option<String>,
    },
    CardReview {
        number: u32,
        #[serde(default)]
        fresh: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        role: Option<String>,
    },
    CardRole {
        number: u32,
        #[serde(default)]
        role: Option<String>,
        #[serde(default)]
        by: Option<String>,
    },
    CardEdit {
        number: u32,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        conditions: Option<Vec<String>>,
        #[serde(default)]
        by: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seen: Option<crate::board::merge::Seen>,
    },
    CardSave {
        message: String,
        #[serde(default)]
        node: Option<i64>,
    },
    Shot {
        spec: Box<ShotSpec>,
        #[serde(default)]
        node: Option<i64>,
    },
    Table {
        file: String,
        spec: Box<crate::table::Spec>,
        #[serde(default)]
        cwd: Option<String>,
        #[serde(default)]
        node: Option<i64>,
    },
    CardPropose {
        number: u32,
        conditions: Vec<String>,
    },
    CardAssign {
        number: u32,
        #[serde(default)]
        to: Option<String>,
        #[serde(default)]
        by: Option<String>,
        #[serde(default)]
        note: Option<String>,
    },
    CardComment {
        number: u32,
        body: String,
        #[serde(default)]
        by: Option<String>,
    },
    BoardSync {
        op: crate::board::sync::SyncOp,
    },
    CardCleanup {
        number: u32,
    },
    ServiceAdd {
        name: String,
        repo: String,
    },
    ServiceList,
    ServiceEnd {
        service: String,
        #[serde(default)]
        feature: Option<String>,
        by: String,
        #[serde(default)]
        yes: bool,
    },
    Report {
        #[serde(default)]
        since: Option<String>,
        #[serde(default)]
        until: Option<String>,
        #[serde(default)]
        service: Option<String>,
    },
    Hr {
        op: hr::HrOp,
    },
    Personal {
        op: crate::personal::Op,
    },
    Ask {
        op: ask::AskOp,
    },
    WebOpen,
    PickFolder {
        purpose: FolderPurpose,
        #[serde(default)]
        start: Option<String>,
    },
    ScheduleAdd {
        #[serde(default)]
        node_id: Option<i64>,
        #[serde(default)]
        card: Option<u32>,
        at: String,
        #[serde(default)]
        every: Option<String>,
        message: String,
        #[serde(default)]
        permission: Option<String>,
        #[serde(default)]
        auth: Option<String>,
        #[serde(default)]
        model: Option<String>,
        #[serde(default)]
        budget_usd: Option<String>,
        #[serde(default)]
        max_runs: Option<u32>,
        #[serde(default)]
        expires: Option<String>,
    },
    ScheduleList,
    ScheduleRemove {
        id: i64,
    },
    ReadyStart {
        id: i64,
        #[serde(default)]
        by: Option<String>,
    },
    ReadySkip {
        id: i64,
        #[serde(default)]
        by: Option<String>,
    },
    Trigger {
        from: String,
        #[serde(default)]
        node_id: Option<i64>,
        #[serde(default)]
        card: Option<u32>,
        message: String,
    },
    /// [`Response::Curator`].
    Team {
        op: team::TeamOp,
    },
    Split {
        op: split::SplitOp,
    },
    Curator {
        op: curator::CuratorOp,
    },
    /// [`Response::Roles`].
    Roles {
        #[serde(default)]
        node: Option<i64>,
        #[serde(default)]
        role: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        card: Option<u32>,
    },
    /// [`Response::Agents`].
    Agents {
        op: agents::AgentsOp,
    },
    Hosting {
        op: hosting::HostingOp,
    },
    Shutdown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewNow {
    pub node: i64,
    pub role: String,
    pub latest: bool,
    pub check: bool,
    pub why: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TurnReport {
    pub node_id: i64,
    pub turn_id: i64,
    pub session_id: String,
    pub outcome: String,
    pub is_error: bool,
    pub text: String,
    pub cost_usd: Option<f64>,
    pub duration_ms: Option<i64>,
    pub assistant_uuids: Vec<String>,
    pub pid: u32,
    #[serde(default)]
    pub notices: Vec<String>,
    #[serde(default)]
    pub ledger_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LimitSeen {
    pub provider: String,
    pub auth: String,
    pub seen_at: i64,
    pub status: String,
    pub windows: Vec<crate::adapter::limit::LimitWindow>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FolderPurpose {
    New,
    Knowledge,
    Repo,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnTools {
    pub write: bool,
    pub run: bool,
    pub cwd: std::path::PathBuf,
    pub tmp: std::path::PathBuf,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub node: Node,
    pub running_pid: Option<u32>,
    pub turns: Vec<Turn>,
    pub messages: Vec<AssistantMessage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShotSpec {
    pub file: String,
    pub sizes: Vec<(u32, u32)>,
    pub wait: u32,
    #[serde(default)]
    pub script: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Response {
    Team {
        view: Box<team::View>,
    },
    SplitMarks {
        marks: Box<split::Marks>,
    },
    Split {
        view: Box<split::View>,
    },
    Shot {
        text: String,
        files: Vec<String>,
    },
    Table {
        text: String,
    },
    CardClash {
        clash: crate::board::merge::EditClash,
    },
    Limits {
        limits: Vec<LimitSeen>,
    },
    Pong {
        version: String,
        pid: u32,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        notices: Vec<String>,
    },
    Node {
        node: Box<Node>,
    },
    Nodes {
        nodes: Vec<Node>,
    },
    Turn {
        report: Box<TurnReport>,
    },
    Session {
        info: Box<SessionInfo>,
    },
    TurnTools {
        tools: TurnTools,
    },
    Running {
        node_ids: Vec<i64>,
    },
    Ledger {
        entries: Vec<LedgerSummary>,
        total: i64,
    },
    LedgerEntry {
        entry: Box<LedgerEntry>,
    },
    LedgerStats {
        counts: Vec<TypeCount>,
    },
    Knowledge {
        path: Option<String>,
        #[serde(default)]
        hr: Option<String>,
        #[serde(default)]
        stale: bool,
    },
    ConnectAsk {
        path: String,
    },
    Cards {
        cards: Vec<Card>,
        problems: Vec<String>,
        #[serde(default, skip_serializing_if = "is_zero")]
        unrecorded: usize,
    },
    Card {
        card: Box<Card>,
    },
    CardFound {
        lines: Vec<String>,
    },
    CardChange {
        change: Box<Change>,
    },
    CardSession {
        node: Box<Node>,
        change: Box<Change>,
    },
    Services {
        services: Vec<ServiceRepo>,
        #[serde(default)]
        notices: Vec<String>,
    },
    EndPreview {
        scope: String,
        cards: Vec<Card>,
    },
    Report {
        report: Box<Report>,
    },
    Personal {
        view: Box<crate::personal::View>,
    },
    Questions {
        view: Box<ask::AskView>,
    },
    Web {
        url: String,
    },
    Folder {
        #[serde(default)]
        path: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        empty: Option<bool>,
    },
    Schedules {
        schedules: Vec<Schedule>,
        #[serde(default)]
        ready: Vec<ReadyRun>,
        #[serde(default)]
        notices: Vec<String>,
    },
    Started {
        node_id: i64,
        #[serde(default)]
        notices: Vec<String>,
    },
    Curator {
        view: Box<curator::View>,
    },
    Delegated {
        delegation: Box<Delegation>,
        #[serde(default)]
        notices: Vec<String>,
    },
    Waited {
        running: bool,
        #[serde(default)]
        delegation: Option<Box<Delegation>>,
        #[serde(default)]
        entry: Option<Box<LedgerEntry>>,
        #[serde(default)]
        outstanding: Vec<i64>,
    },
    Delegations {
        items: Vec<Delegation>,
    },
    Agents {
        view: Box<agents::AgentsView>,
    },
    Roles {
        roles: Vec<crate::law::View>,
        #[serde(default)]
        node: Option<Box<crate::law::View>>,
        #[serde(default)]
        gaps: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        reviews: Vec<ReviewNow>,
    },
    Hosting {
        view: Box<hosting::View>,
    },
    BoardSync {
        view: Box<crate::board::sync::SyncView>,
    },
    Ok,
    Error {
        message: String,
    },
}

pub fn write_line<T: Serialize>(w: &mut impl Write, value: &T) -> io::Result<()> {
    let mut buf = serde_json::to_vec(value).map_err(io::Error::other)?;
    buf.push(b'\n');
    w.write_all(&buf)?;
    w.flush()
}

pub fn line_len<T: Serialize>(value: &T) -> Option<u64> {
    serde_json::to_vec(value).ok().map(|v| v.len() as u64 + 1)
}

pub fn read_line<T: for<'de> Deserialize<'de>>(r: impl Read) -> io::Result<T> {
    let mut reader = BufReader::new(r.take(MAX_LINE));
    let mut line = String::new();
    let n = reader.read_line(&mut line)?;
    if n == 0 || !line.ends_with('\n') {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            t!("줄이 끝나기 전에 연결이 닫혔습니다"),
        ));
    }
    serde_json::from_str(line.trim_end()).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 요청은_한_줄_json으로_왕복한다() {
        let req = Request::NodeAdd(NewNode {
            parent_id: Some(1),
            kind: "card".into(),
            title: "줄바꿈\n과 \"따옴표\" 포함".into(),
        });
        let mut buf = Vec::new();
        write_line(&mut buf, &req).unwrap();
        assert_eq!(buf.iter().filter(|b| **b == b'\n').count(), 1);
        let back: Request = read_line(&buf[..]).unwrap();
        assert_eq!(back, req);
    }

    #[test]
    fn 세션_요청은_선택_사항_없이도_읽힌다() {
        let r: Request =
            serde_json::from_str(r#"{"cmd":"session_send","node_id":3,"message":"안녕"}"#).unwrap();
        assert_eq!(
            r,
            Request::SessionSend {
                node_id: 3,
                message: "안녕".into(),
                options: TurnOptions::default()
            }
        );
        let r: Request =
            serde_json::from_str(r#"{"cmd":"session_fork","node_id":3,"title":"자식"}"#).unwrap();
        assert_eq!(
            r,
            Request::SessionFork {
                node_id: 3,
                title: "자식".into(),
                kind: None,
                at: None
            }
        );
    }

    #[test]
    fn 요청_형식() {
        let s = serde_json::to_string(&Request::NodeList).unwrap();
        assert_eq!(s, r#"{"cmd":"node_list"}"#);
        let r: Request = serde_json::from_str(r#"{"cmd":"ledger_list"}"#).unwrap();
        assert_eq!(
            r,
            Request::LedgerList {
                node_id: None,
                limit: None
            }
        );
    }
}
