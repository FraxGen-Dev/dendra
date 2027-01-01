use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::adapter::Usage;
use crate::t;

pub const KINDS: &[&str] = &["company", "service", "feature", "card", "request"];

pub const SCHEMA_VERSION: i64 = 15;

const SCHEMA_V1: &str = "
CREATE TABLE node (
    id                INTEGER PRIMARY KEY,
    parent_id         INTEGER REFERENCES node(id),
    kind              TEXT NOT NULL
                      CHECK (kind IN ('company', 'service', 'feature', 'card', 'request')),
    title             TEXT NOT NULL CHECK (length(title) > 0),
    provider          TEXT CHECK (provider IN ('claude', 'codex')),
    native_session_id TEXT,
    fork_point        TEXT,
    worktree          TEXT,
    stage             TEXT CHECK (stage IN ('plan', 'dev', 'verify', 'ops')),
    status            TEXT,
    created_at        TEXT NOT NULL,
    last_used_at      TEXT
);
CREATE INDEX node_parent ON node(parent_id);
";

const SCHEMA_V2: &str = "
CREATE TABLE turn (
    id          INTEGER PRIMARY KEY,
    node_id     INTEGER NOT NULL REFERENCES node(id),
    started_at  TEXT NOT NULL,
    ended_at    TEXT,
    outcome     TEXT,
    is_error    INTEGER,
    cost_usd    REAL,
    duration_ms INTEGER
);
CREATE INDEX turn_node ON turn(node_id);
CREATE TABLE assistant_message (
    id      INTEGER PRIMARY KEY,
    uuid    TEXT NOT NULL UNIQUE,
    turn_id INTEGER NOT NULL REFERENCES turn(id),
    preview TEXT NOT NULL
);
CREATE INDEX assistant_message_turn ON assistant_message(turn_id);
";

const SCHEMA_V3: &str = "
ALTER TABLE node ADD COLUMN cwd TEXT;
UPDATE node SET cwd = worktree, worktree = NULL
    WHERE native_session_id IS NOT NULL AND worktree IS NOT NULL;
";

const SCHEMA_V4: &str = "
CREATE TABLE ledger (
    id                    INTEGER PRIMARY KEY,
    requested_at          TEXT NOT NULL,
    recorded_at           TEXT NOT NULL,
    request               TEXT NOT NULL,
    requester             TEXT NOT NULL CHECK (length(requester) > 0),
    node_id               INTEGER NOT NULL REFERENCES node(id),
    turn_id               INTEGER REFERENCES turn(id),
    session_id            TEXT,
    request_type          TEXT CHECK (request_type IS NULL OR length(trim(request_type)) > 0),
    duration_ms           INTEGER,
    wall_ms               INTEGER NOT NULL,
    input_tokens          INTEGER,
    output_tokens         INTEGER,
    cache_creation_tokens INTEGER,
    cache_read_tokens     INTEGER,
    cost_usd              REAL,
    files                 TEXT NOT NULL CHECK (json_valid(files) AND json_type(files) = 'array'),
    git_checked           INTEGER NOT NULL CHECK (git_checked IN (0, 1)),
    outcome               TEXT NOT NULL,
    is_error              INTEGER NOT NULL CHECK (is_error IN (0, 1)),
    result_text           TEXT NOT NULL
);
CREATE INDEX ledger_node ON ledger(node_id);
CREATE TRIGGER ledger_no_delete BEFORE DELETE ON ledger
BEGIN
    SELECT RAISE(ABORT, '작업 대장은 추가만 합니다. 줄을 지울 수 없습니다.');
END;
CREATE TRIGGER ledger_no_replace BEFORE INSERT ON ledger
WHEN EXISTS (SELECT 1 FROM ledger WHERE id = NEW.id)
BEGIN
    SELECT RAISE(ABORT, '작업 대장은 추가만 합니다. 있는 줄을 덮어쓸 수 없습니다.');
END;
CREATE TRIGGER ledger_no_update BEFORE UPDATE ON ledger
WHEN NOT (
    OLD.request_type IS NULL AND NEW.request_type IS NOT NULL
    AND NEW.id IS OLD.id
    AND NEW.requested_at IS OLD.requested_at
    AND NEW.recorded_at IS OLD.recorded_at
    AND NEW.request IS OLD.request
    AND NEW.requester IS OLD.requester
    AND NEW.node_id IS OLD.node_id
    AND NEW.turn_id IS OLD.turn_id
    AND NEW.session_id IS OLD.session_id
    AND NEW.duration_ms IS OLD.duration_ms
    AND NEW.wall_ms IS OLD.wall_ms
    AND NEW.input_tokens IS OLD.input_tokens
    AND NEW.output_tokens IS OLD.output_tokens
    AND NEW.cache_creation_tokens IS OLD.cache_creation_tokens
    AND NEW.cache_read_tokens IS OLD.cache_read_tokens
    AND NEW.cost_usd IS OLD.cost_usd
    AND NEW.files IS OLD.files
    AND NEW.git_checked IS OLD.git_checked
    AND NEW.outcome IS OLD.outcome
    AND NEW.is_error IS OLD.is_error
    AND NEW.result_text IS OLD.result_text
)
BEGIN
    SELECT RAISE(ABORT, '작업 대장은 추가만 합니다. 비어 있는 유형을 채우는 것 말고는 고칠 수 없습니다.');
END;
";

const SCHEMA_V5: &str = "
DROP TRIGGER ledger_no_delete;
DROP TRIGGER ledger_no_replace;
DROP TRIGGER ledger_no_update;
DROP INDEX ledger_node;
ALTER TABLE ledger RENAME TO ledger_v4;
CREATE TABLE ledger (
    id                    INTEGER PRIMARY KEY CHECK (id > 0),
    requested_at          TEXT NOT NULL,
    recorded_at           TEXT NOT NULL,
    request               TEXT NOT NULL,
    requester             TEXT NOT NULL CHECK (length(requester) > 0),
    node_id               INTEGER NOT NULL REFERENCES node(id),
    turn_id               INTEGER REFERENCES turn(id),
    session_id            TEXT,
    request_type          TEXT CHECK (request_type IS NULL OR length(trim(request_type)) > 0),
    duration_ms           INTEGER,
    wall_ms               INTEGER NOT NULL,
    input_tokens          INTEGER,
    output_tokens         INTEGER,
    cache_creation_tokens INTEGER,
    cache_read_tokens     INTEGER,
    cost_usd              REAL,
    files                 TEXT NOT NULL CHECK (json_valid(files) AND json_type(files) = 'array'),
    git_checked           INTEGER NOT NULL CHECK (git_checked IN (0, 1)),
    outcome               TEXT NOT NULL,
    is_error              INTEGER NOT NULL CHECK (is_error IN (0, 1)),
    result_text           TEXT NOT NULL
);
INSERT INTO ledger (id, requested_at, recorded_at, request, requester, node_id, turn_id,
        session_id, request_type, duration_ms, wall_ms, input_tokens, output_tokens,
        cache_creation_tokens, cache_read_tokens, cost_usd, files, git_checked, outcome,
        is_error, result_text)
    SELECT id, requested_at, recorded_at, request, requester, node_id, turn_id,
        session_id, request_type, duration_ms, wall_ms, input_tokens, output_tokens,
        cache_creation_tokens, cache_read_tokens, cost_usd, files, git_checked, outcome,
        is_error, result_text
    FROM ledger_v4 WHERE id > 0 ORDER BY id;
INSERT INTO ledger (requested_at, recorded_at, request, requester, node_id, turn_id,
        session_id, request_type, duration_ms, wall_ms, input_tokens, output_tokens,
        cache_creation_tokens, cache_read_tokens, cost_usd, files, git_checked, outcome,
        is_error, result_text)
    SELECT requested_at, recorded_at, request, requester, node_id, turn_id,
        session_id, request_type, duration_ms, wall_ms, input_tokens, output_tokens,
        cache_creation_tokens, cache_read_tokens, cost_usd, files, git_checked, outcome,
        is_error, result_text
    FROM ledger_v4 WHERE id <= 0 ORDER BY id;
DROP TABLE ledger_v4;
CREATE INDEX ledger_node ON ledger(node_id);
CREATE TRIGGER ledger_no_delete BEFORE DELETE ON ledger
BEGIN
    SELECT RAISE(ABORT, '작업 대장은 추가만 합니다. 줄을 지울 수 없습니다.');
END;
CREATE TRIGGER ledger_no_replace BEFORE INSERT ON ledger
WHEN NEW.id > 0 AND EXISTS (SELECT 1 FROM ledger WHERE id = NEW.id)
BEGIN
    SELECT RAISE(ABORT, '작업 대장은 추가만 합니다. 있는 줄을 덮어쓸 수 없습니다.');
END;
CREATE TRIGGER ledger_no_update BEFORE UPDATE ON ledger
WHEN NOT (
    OLD.request_type IS NULL AND NEW.request_type IS NOT NULL
    AND NEW.id IS OLD.id
    AND NEW.requested_at IS OLD.requested_at
    AND NEW.recorded_at IS OLD.recorded_at
    AND NEW.request IS OLD.request
    AND NEW.requester IS OLD.requester
    AND NEW.node_id IS OLD.node_id
    AND NEW.turn_id IS OLD.turn_id
    AND NEW.session_id IS OLD.session_id
    AND NEW.duration_ms IS OLD.duration_ms
    AND NEW.wall_ms IS OLD.wall_ms
    AND NEW.input_tokens IS OLD.input_tokens
    AND NEW.output_tokens IS OLD.output_tokens
    AND NEW.cache_creation_tokens IS OLD.cache_creation_tokens
    AND NEW.cache_read_tokens IS OLD.cache_read_tokens
    AND NEW.cost_usd IS OLD.cost_usd
    AND NEW.files IS OLD.files
    AND NEW.git_checked IS OLD.git_checked
    AND NEW.outcome IS OLD.outcome
    AND NEW.is_error IS OLD.is_error
    AND NEW.result_text IS OLD.result_text
)
BEGIN
    SELECT RAISE(ABORT, '작업 대장은 추가만 합니다. 비어 있는 유형을 채우는 것 말고는 고칠 수 없습니다.');
END;
";

const SCHEMA_V6: &str = "
CREATE TABLE setting (
    key        TEXT PRIMARY KEY CHECK (length(key) > 0),
    value      TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
";

const SCHEMA_V7: &str = "
CREATE TABLE service (
    name       TEXT PRIMARY KEY CHECK (length(name) > 0),
    repo       TEXT NOT NULL CHECK (length(repo) > 0),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE worktree (
    node_id    INTEGER PRIMARY KEY REFERENCES node(id),
    service    TEXT NOT NULL,
    path       TEXT NOT NULL,
    branch     TEXT NOT NULL,
    base       TEXT NOT NULL,
    created_at TEXT NOT NULL
);
";

const SCHEMA_V8: &str = "
DROP TRIGGER ledger_no_update;
ALTER TABLE ledger ADD COLUMN auth TEXT CHECK (auth IS NULL OR auth IN ('login', 'api_key', 'cloud', 'profile'));
ALTER TABLE ledger ADD COLUMN auth_env TEXT;
ALTER TABLE ledger ADD COLUMN cause TEXT NOT NULL DEFAULT 'person'
    CHECK (cause IN ('person', 'schedule', 'handoff', 'trigger'));
ALTER TABLE ledger ADD COLUMN cause_ref TEXT;
CREATE TRIGGER ledger_no_update BEFORE UPDATE ON ledger
WHEN NOT (
    OLD.request_type IS NULL AND NEW.request_type IS NOT NULL
    AND NEW.id IS OLD.id
    AND NEW.requested_at IS OLD.requested_at
    AND NEW.recorded_at IS OLD.recorded_at
    AND NEW.request IS OLD.request
    AND NEW.requester IS OLD.requester
    AND NEW.node_id IS OLD.node_id
    AND NEW.turn_id IS OLD.turn_id
    AND NEW.session_id IS OLD.session_id
    AND NEW.duration_ms IS OLD.duration_ms
    AND NEW.wall_ms IS OLD.wall_ms
    AND NEW.input_tokens IS OLD.input_tokens
    AND NEW.output_tokens IS OLD.output_tokens
    AND NEW.cache_creation_tokens IS OLD.cache_creation_tokens
    AND NEW.cache_read_tokens IS OLD.cache_read_tokens
    AND NEW.cost_usd IS OLD.cost_usd
    AND NEW.files IS OLD.files
    AND NEW.git_checked IS OLD.git_checked
    AND NEW.outcome IS OLD.outcome
    AND NEW.is_error IS OLD.is_error
    AND NEW.result_text IS OLD.result_text
    AND NEW.auth IS OLD.auth
    AND NEW.auth_env IS OLD.auth_env
    AND NEW.cause IS OLD.cause
    AND NEW.cause_ref IS OLD.cause_ref
)
BEGIN
    SELECT RAISE(ABORT, '작업 대장은 추가만 합니다. 비어 있는 유형을 채우는 것 말고는 고칠 수 없습니다.');
END;
CREATE TABLE schedule (
    id               INTEGER PRIMARY KEY CHECK (id > 0),
    node_id          INTEGER NOT NULL REFERENCES node(id),
    card             INTEGER,
    message          TEXT NOT NULL CHECK (length(trim(message)) > 0),
    next_at          TEXT,
    every_minutes    INTEGER CHECK (every_minutes IS NULL OR every_minutes >= 10),
    permission_mode  TEXT NOT NULL,
    auth             TEXT NOT NULL CHECK (auth IN ('login', 'api_key')),
    model            TEXT,
    max_budget_cents INTEGER CHECK (max_budget_cents IS NULL OR max_budget_cents > 0),
    created_by       TEXT NOT NULL CHECK (length(created_by) > 0),
    created_at       TEXT NOT NULL,
    last_at          TEXT,
    last_outcome     TEXT,
    last_ledger_id   INTEGER
);
CREATE TABLE handoff (
    card       INTEGER PRIMARY KEY,
    from_card  INTEGER NOT NULL UNIQUE,
    root_card  INTEGER NOT NULL,
    depth      INTEGER NOT NULL CHECK (depth >= 1),
    node_id    INTEGER REFERENCES node(id),
    state      TEXT NOT NULL CHECK (state IN ('started', 'stopped', 'ready')),
    note       TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE TABLE ready_run (
    id          INTEGER PRIMARY KEY CHECK (id > 0),
    node_id     INTEGER NOT NULL REFERENCES node(id),
    card        INTEGER,
    message     TEXT NOT NULL CHECK (length(trim(message)) > 0),
    options     TEXT NOT NULL,
    auth        TEXT NOT NULL CHECK (auth IN ('login', 'inherit')),
    source      TEXT NOT NULL CHECK (source IN ('schedule', 'handoff')),
    source_ref  TEXT NOT NULL,
    schedule_id INTEGER,
    state       TEXT NOT NULL DEFAULT 'waiting' CHECK (state IN ('waiting', 'started', 'skipped')),
    created_at  TEXT NOT NULL,
    decided_by  TEXT,
    decided_at  TEXT,
    ledger_id   INTEGER,
    last_error  TEXT
);
";

const SCHEMA_V9: &str = "
DROP TRIGGER ledger_no_update;
ALTER TABLE ledger ADD COLUMN card_actions TEXT NOT NULL DEFAULT '[]'
    CHECK (json_valid(card_actions) AND json_type(card_actions) = 'array');
CREATE TRIGGER ledger_no_update BEFORE UPDATE ON ledger
WHEN NOT (
    OLD.request_type IS NULL AND NEW.request_type IS NOT NULL
    AND NEW.id IS OLD.id
    AND NEW.requested_at IS OLD.requested_at
    AND NEW.recorded_at IS OLD.recorded_at
    AND NEW.request IS OLD.request
    AND NEW.requester IS OLD.requester
    AND NEW.node_id IS OLD.node_id
    AND NEW.turn_id IS OLD.turn_id
    AND NEW.session_id IS OLD.session_id
    AND NEW.duration_ms IS OLD.duration_ms
    AND NEW.wall_ms IS OLD.wall_ms
    AND NEW.input_tokens IS OLD.input_tokens
    AND NEW.output_tokens IS OLD.output_tokens
    AND NEW.cache_creation_tokens IS OLD.cache_creation_tokens
    AND NEW.cache_read_tokens IS OLD.cache_read_tokens
    AND NEW.cost_usd IS OLD.cost_usd
    AND NEW.files IS OLD.files
    AND NEW.git_checked IS OLD.git_checked
    AND NEW.outcome IS OLD.outcome
    AND NEW.is_error IS OLD.is_error
    AND NEW.result_text IS OLD.result_text
    AND NEW.auth IS OLD.auth
    AND NEW.auth_env IS OLD.auth_env
    AND NEW.cause IS OLD.cause
    AND NEW.cause_ref IS OLD.cause_ref
    AND NEW.card_actions IS OLD.card_actions
)
BEGIN
    SELECT RAISE(ABORT, '작업 대장은 추가만 합니다. 비어 있는 유형을 채우는 것 말고는 고칠 수 없습니다.');
END;
";

const SCHEMA_V10: &str = "
ALTER TABLE schedule ADD COLUMN max_runs INTEGER CHECK (max_runs IS NULL OR max_runs >= 1);
ALTER TABLE schedule ADD COLUMN expires_at TEXT;
ALTER TABLE schedule ADD COLUMN runs INTEGER NOT NULL DEFAULT 0 CHECK (runs >= 0);
ALTER TABLE schedule ADD COLUMN off_reason TEXT;
";

const SCHEMA_V11: &str = "
CREATE TABLE delegation (
    id          INTEGER PRIMARY KEY CHECK (id > 0),
    from_node   INTEGER NOT NULL REFERENCES node(id),
    to_node     INTEGER NOT NULL REFERENCES node(id),
    task        TEXT NOT NULL,
    root        INTEGER REFERENCES delegation(id),
    depth       INTEGER NOT NULL DEFAULT 2 CHECK (depth >= 2),
    report_to   INTEGER REFERENCES node(id),
    started_at  TEXT NOT NULL,
    ended_at    TEXT,
    ledger_id   INTEGER UNIQUE REFERENCES ledger(id),
    denied      TEXT NOT NULL DEFAULT '[]'
        CHECK (json_valid(denied) AND json_type(denied) = 'array'),
    up_note     TEXT,
    seen_at     TEXT,
    seen_how    TEXT CHECK (seen_how IS NULL OR seen_how IN ('wait', 'turn', 'up', 'person', 'cancel')),
    continued   TEXT CHECK (continued IS NULL OR continued IN ('auto', 'ready')),
    CHECK ((seen_at IS NULL) = (seen_how IS NULL)),
    CHECK (ledger_id IS NULL OR ended_at IS NOT NULL)
);
CREATE INDEX delegation_report ON delegation(report_to, seen_at);
CREATE INDEX delegation_root ON delegation(root);
";

const SCHEMA_V12: &str = "
ALTER TABLE worktree ADD COLUMN git_id TEXT;
";

const SCHEMA_V13: &str = "
DROP TRIGGER ledger_no_update;
ALTER TABLE ledger ADD COLUMN model TEXT;
CREATE TRIGGER ledger_no_update BEFORE UPDATE ON ledger
WHEN NOT (
    OLD.request_type IS NULL AND NEW.request_type IS NOT NULL
    AND NEW.id IS OLD.id
    AND NEW.requested_at IS OLD.requested_at
    AND NEW.recorded_at IS OLD.recorded_at
    AND NEW.request IS OLD.request
    AND NEW.requester IS OLD.requester
    AND NEW.node_id IS OLD.node_id
    AND NEW.turn_id IS OLD.turn_id
    AND NEW.session_id IS OLD.session_id
    AND NEW.duration_ms IS OLD.duration_ms
    AND NEW.wall_ms IS OLD.wall_ms
    AND NEW.input_tokens IS OLD.input_tokens
    AND NEW.output_tokens IS OLD.output_tokens
    AND NEW.cache_creation_tokens IS OLD.cache_creation_tokens
    AND NEW.cache_read_tokens IS OLD.cache_read_tokens
    AND NEW.cost_usd IS OLD.cost_usd
    AND NEW.files IS OLD.files
    AND NEW.git_checked IS OLD.git_checked
    AND NEW.outcome IS OLD.outcome
    AND NEW.is_error IS OLD.is_error
    AND NEW.result_text IS OLD.result_text
    AND NEW.auth IS OLD.auth
    AND NEW.auth_env IS OLD.auth_env
    AND NEW.cause IS OLD.cause
    AND NEW.cause_ref IS OLD.cause_ref
    AND NEW.card_actions IS OLD.card_actions
    AND NEW.model IS OLD.model
)
BEGIN
    SELECT RAISE(ABORT, '작업 대장은 추가만 합니다. 비어 있는 유형을 채우는 것 말고는 고칠 수 없습니다.');
END;
";

const SCHEMA_V14: &str = "
CREATE TABLE board_op (
    id          INTEGER PRIMARY KEY CHECK (id > 0),
    repo        TEXT NOT NULL,
    card        INTEGER NOT NULL,
    kind        TEXT NOT NULL,
    body        TEXT NOT NULL,
    who         TEXT NOT NULL,
    node        INTEGER,
    today       TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    state       TEXT NOT NULL CHECK (state IN ('pending', 'turn_wait', 'pushed', 'dropped')),
    commit_hash TEXT,
    note        TEXT,
    after_done  INTEGER NOT NULL DEFAULT 0,
    done_at     TEXT
);
CREATE INDEX board_op_open ON board_op (repo, state);
";

const SCHEMA_V15: &str = "
DROP TRIGGER ledger_no_update;
ALTER TABLE ledger ADD COLUMN cost_base_usd REAL;
ALTER TABLE ledger ADD COLUMN cost_base_unread INTEGER NOT NULL DEFAULT 0 CHECK (cost_base_unread IN (0, 1));
CREATE TRIGGER ledger_no_update BEFORE UPDATE ON ledger
WHEN NOT (
    OLD.request_type IS NULL AND NEW.request_type IS NOT NULL
    AND NEW.id IS OLD.id
    AND NEW.requested_at IS OLD.requested_at
    AND NEW.recorded_at IS OLD.recorded_at
    AND NEW.request IS OLD.request
    AND NEW.requester IS OLD.requester
    AND NEW.node_id IS OLD.node_id
    AND NEW.turn_id IS OLD.turn_id
    AND NEW.session_id IS OLD.session_id
    AND NEW.duration_ms IS OLD.duration_ms
    AND NEW.wall_ms IS OLD.wall_ms
    AND NEW.input_tokens IS OLD.input_tokens
    AND NEW.output_tokens IS OLD.output_tokens
    AND NEW.cache_creation_tokens IS OLD.cache_creation_tokens
    AND NEW.cache_read_tokens IS OLD.cache_read_tokens
    AND NEW.cost_usd IS OLD.cost_usd
    AND NEW.files IS OLD.files
    AND NEW.git_checked IS OLD.git_checked
    AND NEW.outcome IS OLD.outcome
    AND NEW.is_error IS OLD.is_error
    AND NEW.result_text IS OLD.result_text
    AND NEW.auth IS OLD.auth
    AND NEW.auth_env IS OLD.auth_env
    AND NEW.cause IS OLD.cause
    AND NEW.cause_ref IS OLD.cause_ref
    AND NEW.card_actions IS OLD.card_actions
    AND NEW.model IS OLD.model
    AND NEW.cost_base_usd IS OLD.cost_base_usd
    AND NEW.cost_base_unread IS OLD.cost_base_unread
)
BEGIN
    SELECT RAISE(ABORT, '작업 대장은 추가만 합니다. 비어 있는 유형을 채우는 것 말고는 고칠 수 없습니다.');
END;
CREATE VIEW ledger_cost AS
SELECT id,
       CASE WHEN prev IS NULL THEN max(cost_usd, 0)
            WHEN cost_usd >= prev THEN max(cost_usd - prev, 0)
            ELSE max(cost_usd, 0) END AS turn_cost,
       cost_usd + coalesce(cost_base_usd, 0) AS session_cost,
       coalesce(prev > 0 AND cost_usd >= prev, 0) AS cost_guessed
FROM (
    SELECT l.id, l.cost_usd, l.cost_base_usd,
           CASE WHEN l.cost_usd IS NOT NULL AND l.cost_base_usd IS NULL AND l.session_id IS NOT NULL THEN max(coalesce(
               (SELECT p.cost_usd + coalesce(p.cost_base_usd, 0) FROM ledger p
                 WHERE p.node_id = l.node_id AND p.session_id = l.session_id AND p.id < l.id
                   AND p.cost_usd IS NOT NULL
                 ORDER BY p.id DESC LIMIT 1),
               (SELECT p.cost_usd + coalesce(p.cost_base_usd, 0) FROM ledger p JOIN node n ON n.id = l.node_id
                 WHERE n.fork_point IS NOT NULL AND p.node_id = n.parent_id AND p.id < l.id
                   AND p.cost_usd IS NOT NULL
                   AND NOT EXISTS (SELECT 1 FROM ledger q WHERE q.node_id = l.node_id AND q.id < l.id
                                   AND q.cost_usd IS NOT NULL)
                 ORDER BY p.id DESC LIMIT 1),
               0), 0) END AS prev
    FROM ledger l
);
";

const SCHEMA_STEPS: [&str; SCHEMA_VERSION as usize] = [
    SCHEMA_V1, SCHEMA_V2, SCHEMA_V3, SCHEMA_V4, SCHEMA_V5, SCHEMA_V6, SCHEMA_V7, SCHEMA_V8,
    SCHEMA_V9, SCHEMA_V10, SCHEMA_V11, SCHEMA_V12, SCHEMA_V13, SCHEMA_V14, SCHEMA_V15,
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoardOp {
    pub id: i64,
    pub repo: String,
    pub card: u32,
    pub kind: String,
    pub body: String,
    pub who: String,
    pub node: Option<i64>,
    pub today: String,
    pub created_at: String,
    pub state: String,
    pub commit_hash: Option<String>,
    pub note: Option<String>,
    pub after_done: bool,
    pub done_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NewBoardOp<'a> {
    pub repo: &'a str,
    pub card: u32,
    pub kind: &'a str,
    pub body: &'a str,
    pub who: &'a str,
    pub node: Option<i64>,
    pub today: &'a str,
    pub state: &'a str,
}

const BOARD_OP_COLS: &str = "id, repo, card, kind, body, who, node, today, created_at, state, commit_hash, \
                             note, after_done, done_at";

fn board_op_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<BoardOp> {
    Ok(BoardOp {
        id: r.get(0)?,
        repo: r.get(1)?,
        card: r.get::<_, i64>(2)? as u32,
        kind: r.get(3)?,
        body: r.get(4)?,
        who: r.get(5)?,
        node: r.get(6)?,
        today: r.get(7)?,
        created_at: r.get(8)?,
        state: r.get(9)?,
        commit_hash: r.get(10)?,
        note: r.get(11)?,
        after_done: r.get::<_, i64>(12)? != 0,
        done_at: r.get(13)?,
    })
}

pub const SETTING_KNOWLEDGE_REPO: &str = "knowledge_repo";

pub const SETTING_HR_PLAN: &str = "hr_plan_commit";

const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";

const EXPIRED: &str =
    "'만료 시각 ' || strftime('%Y-%m-%d %H:%M', expires_at, 'localtime') || '에 닿아 껐다'";

const NODE_COLUMNS: &str = "id, parent_id, kind, title, provider, native_session_id, \
     fork_point, cwd, worktree, stage, status, created_at, last_used_at";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub kind: String,
    pub title: String,
    pub provider: Option<String>,
    pub native_session_id: Option<String>,
    pub fork_point: Option<String>,
    pub cwd: Option<String>,
    pub worktree: Option<String>,
    pub stage: Option<String>,
    pub status: Option<String>,
    pub created_at: String,
    pub last_used_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceRepo {
    pub name: String,
    pub repo: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeRecord {
    pub node_id: i64,
    pub service: String,
    pub path: String,
    pub branch: String,
    pub base: String,
    pub created_at: String,
    #[serde(default)]
    pub git_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewNode {
    pub parent_id: Option<i64>,
    pub kind: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    pub id: i64,
    pub node_id: i64,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub outcome: Option<String>,
    pub is_error: Option<bool>,
    pub cost_usd: Option<f64>,
    pub duration_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TurnRecord {
    pub outcome: String,
    pub is_error: bool,
    pub cost_usd: Option<f64>,
    pub duration_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssistantMessage {
    pub uuid: String,
    pub turn_id: i64,
    pub preview: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TouchedFile {
    pub path: String,
    pub tool: bool,
    pub git: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewLedgerEntry {
    pub requested_at: String,
    pub request: String,
    pub requester: String,
    pub node_id: i64,
    pub turn_id: Option<i64>,
    pub session_id: Option<String>,
    pub duration_ms: Option<i64>,
    pub wall_ms: i64,
    pub usage: Option<Usage>,
    pub cost_usd: Option<f64>,
    pub cost_base_usd: Option<f64>,
    pub cost_base_unread: bool,
    pub files: Vec<TouchedFile>,
    pub git_checked: bool,
    pub outcome: String,
    pub is_error: bool,
    pub result_text: String,
    pub run: LedgerRun,
    pub card_actions: Vec<String>,
}

pub const CAUSES: &[&str] = &["person", "schedule", "handoff", "trigger"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerRun {
    #[serde(default)]
    pub auth: Option<String>,
    #[serde(default)]
    pub auth_env: Option<String>,
    pub cause: String,
    #[serde(default)]
    pub cause_ref: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
}

impl Default for LedgerRun {
    fn default() -> Self {
        LedgerRun {
            auth: None,
            auth_env: None,
            cause: "person".into(),
            cause_ref: None,
            model: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LedgerEntry {
    pub id: i64,
    pub requested_at: String,
    pub recorded_at: String,
    pub request: String,
    pub requester: String,
    pub node_id: i64,
    pub turn_id: Option<i64>,
    pub session_id: Option<String>,
    pub request_type: Option<String>,
    pub duration_ms: Option<i64>,
    pub wall_ms: i64,
    pub usage: Option<Usage>,
    /// (`cost_guessed`).
    pub cost_usd: Option<f64>,
    #[serde(default)]
    pub cost_session_usd: Option<f64>,
    #[serde(default)]
    pub cost_guessed: bool,
    #[serde(default)]
    pub cost_unread: bool,
    pub files: Vec<TouchedFile>,
    pub git_checked: bool,
    pub outcome: String,
    pub is_error: bool,
    pub result_text: String,
    #[serde(default)]
    pub run: LedgerRun,
    #[serde(default)]
    pub card_actions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delegation {
    pub id: i64,
    pub from_node: i64,
    pub to_node: i64,
    pub task: String,
    pub root: i64,
    #[serde(default)]
    pub depth: u32,
    pub report_to: Option<i64>,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub ledger_id: Option<i64>,
    pub outcome: Option<String>,
    pub is_error: bool,
    /// [`delegation_state`].
    pub state: String,
    pub result_preview: String,
    #[serde(default)]
    pub up_note: Option<String>,
    pub denied: Vec<String>,
    pub seen_at: Option<String>,
    pub seen_how: Option<String>,
    pub continued: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewDelegation {
    pub from_node: i64,
    pub to_node: i64,
    pub message: String,
    pub root: Option<i64>,
    pub depth: u32,
}

pub const DELEGATION_PREVIEW: i64 = 300;

pub const DELEGATION_UP_NOTE_MAX: usize = 1500;

pub fn delegation_up_lines(up: &str, ledger: Option<i64>) -> Vec<String> {
    let lines: Vec<&str> = up.lines().collect();
    let mut out = Vec::new();
    let mut used = 0;
    for l in &lines {
        let n = l.chars().count();
        if !out.is_empty() && used + n > DELEGATION_UP_NOTE_MAX {
            break;
        }
        used += n;
        out.push(l.to_string());
    }
    if out.len() < lines.len() {
        out.push(t!(
            "…(뒤 {lines_len}줄을 줄였습니다. `dndr log show {v}`로 봅니다)",
            lines_len = lines.len() - out.len(),
            v = ledger.unwrap_or_default()
        ));
    }
    out
}

pub const DELEGATION_TASK: usize = 120;

pub fn delegation_state(outcome: &str, is_error: bool, denied: &[String]) -> &'static str {
    if !denied.is_empty() {
        "blocked"
    } else if matches!(outcome, "stopped" | "interrupted" | "daemon_stopped")
        || outcome.starts_with("aborted")
    {
        "stopped"
    } else if is_error || outcome == "not_started" {
        "error"
    } else {
        "done"
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LedgerSummary {
    pub id: i64,
    pub requested_at: String,
    pub requester: String,
    pub node_id: i64,
    pub request_type: Option<String>,
    pub duration_ms: i64,
    pub tokens: Option<i64>,
    pub cost_usd: Option<f64>,
    pub files: i64,
    pub outcome: String,
    pub is_error: bool,
    pub request_preview: String,
    #[serde(default = "person")]
    pub cause: String,
    #[serde(default)]
    pub auth: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub cost_guessed: bool,
}

fn person() -> String {
    "person".into()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypeCount {
    pub request_type: Option<String>,
    pub count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedule {
    pub id: i64,
    pub node_id: i64,
    pub card: Option<u32>,
    pub message: String,
    pub next_at: Option<String>,
    pub every_minutes: Option<i64>,
    pub permission_mode: String,
    pub auth: String,
    pub model: Option<String>,
    pub max_budget_cents: Option<i64>,
    pub created_by: String,
    pub created_at: String,
    pub last_at: Option<String>,
    pub last_outcome: Option<String>,
    pub last_ledger_id: Option<i64>,
    #[serde(default)]
    pub max_runs: Option<i64>,
    #[serde(default)]
    pub expires_at: Option<String>,
    #[serde(default)]
    pub runs: i64,
    #[serde(default)]
    pub off_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSchedule {
    pub node_id: i64,
    pub card: Option<u32>,
    pub message: String,
    pub next_at: String,
    pub every_minutes: Option<i64>,
    pub permission_mode: String,
    pub auth: String,
    pub model: Option<String>,
    pub max_budget_cents: Option<i64>,
    pub created_by: String,
    pub max_runs: Option<i64>,
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handoff {
    pub card: u32,
    pub from_card: u32,
    pub root_card: u32,
    pub depth: i64,
    pub node_id: Option<i64>,
    pub state: String,
    pub note: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadyRun {
    pub id: i64,
    pub node_id: i64,
    pub card: Option<u32>,
    pub message: String,
    pub options: crate::adapter::TurnOptions,
    pub auth: String,
    /// `schedule`, `handoff`.
    pub source: String,
    pub source_ref: String,
    pub schedule_id: Option<i64>,
    pub state: String,
    pub created_at: String,
    pub decided_by: Option<String>,
    pub decided_at: Option<String>,
    pub ledger_id: Option<i64>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewReadyRun {
    pub node_id: i64,
    pub card: Option<u32>,
    pub message: String,
    pub options: crate::adapter::TurnOptions,
    pub auth: String,
    pub source: String,
    pub source_ref: String,
    pub schedule_id: Option<i64>,
}

pub const READY_HEADS: [&str; 3] = [
    "맡기기 승인 기다림",
    "맡긴 일 결과 이어가기",
    "큐레이터 하루 정리",
];

pub fn ready_source_label(source_ref: &str) -> String {
    let shown = [
        t!("맡기기 승인 기다림"),
        t!("맡긴 일 결과 이어가기"),
        t!("폴폴의 하루 정리"),
    ];
    for (head, shown) in READY_HEADS.iter().zip(shown) {
        if let Some(rest) = source_ref.strip_prefix(head) {
            return format!("{shown}{rest}");
        }
    }
    source_ref.to_string()
}

const SCHEDULE_LAST: &str = "schedule_last_id";

const READY_COLUMNS: &str = "id, node_id, card, message, options, auth, source, source_ref, schedule_id, \
     state, created_at, decided_by, decided_at, ledger_id, last_error";

fn row_to_ready(r: &Row<'_>) -> rusqlite::Result<ReadyRun> {
    let options: String = r.get(4)?;
    Ok(ReadyRun {
        id: r.get(0)?,
        node_id: r.get(1)?,
        card: r.get(2)?,
        message: r.get(3)?,
        options: serde_json::from_str(&options).unwrap_or_default(),
        auth: r.get(5)?,
        source: r.get(6)?,
        source_ref: r.get(7)?,
        schedule_id: r.get(8)?,
        state: r.get(9)?,
        created_at: r.get(10)?,
        decided_by: r.get(11)?,
        decided_at: r.get(12)?,
        ledger_id: r.get(13)?,
        last_error: r.get(14)?,
    })
}

const SCHEDULE_COLUMNS: &str = "id, node_id, card, message, next_at, every_minutes, permission_mode, \
     auth, model, max_budget_cents, created_by, created_at, last_at, last_outcome, last_ledger_id, \
     max_runs, expires_at, runs, off_reason";

fn row_to_schedule(r: &Row<'_>) -> rusqlite::Result<Schedule> {
    Ok(Schedule {
        id: r.get(0)?,
        node_id: r.get(1)?,
        card: r.get(2)?,
        message: r.get(3)?,
        next_at: r.get(4)?,
        every_minutes: r.get(5)?,
        permission_mode: r.get(6)?,
        auth: r.get(7)?,
        model: r.get(8)?,
        max_budget_cents: r.get(9)?,
        created_by: r.get(10)?,
        created_at: r.get(11)?,
        last_at: r.get(12)?,
        last_outcome: r.get(13)?,
        last_ledger_id: r.get(14)?,
        max_runs: r.get(15)?,
        expires_at: r.get(16)?,
        runs: r.get(17)?,
        off_reason: r.get(18)?,
    })
}

const HANDOFF_COLUMNS: &str = "card, from_card, root_card, depth, node_id, state, note, created_at";

fn row_to_handoff(r: &Row<'_>) -> rusqlite::Result<Handoff> {
    Ok(Handoff {
        card: r.get(0)?,
        from_card: r.get(1)?,
        root_card: r.get(2)?,
        depth: r.get(3)?,
        node_id: r.get(4)?,
        state: r.get(5)?,
        note: r.get(6)?,
        created_at: r.get(7)?,
    })
}

const PREVIEW_CHARS: i64 = 60;

const LEDGER_COLUMNS: &str = "id, requested_at, recorded_at, request, requester, node_id, turn_id, \
     session_id, request_type, duration_ms, wall_ms, input_tokens, output_tokens, \
     cache_creation_tokens, cache_read_tokens, c.turn_cost, files, git_checked, outcome, is_error, \
     result_text, auth, auth_env, cause, cause_ref, card_actions, model, c.session_cost, c.cost_guessed, \
     cost_base_unread";

const LEDGER_FROM: &str = "ledger JOIN ledger_cost c USING (id)";

pub struct Store {
    conn: Connection,
    migration_notes: Vec<String>,
}

#[doc(hidden)]
pub const RELEASED_V7_SQL: &str = include_str!("store/schema_v7_released.sql");

#[doc(hidden)]
pub const RELEASED_V8_SQL: &str = include_str!("store/schema_v8_released.sql");

#[doc(hidden)]
pub const RELEASED_V9_SQL: &str = include_str!("store/schema_v9_released.sql");

#[doc(hidden)]
pub const RELEASED_V10_SQL: &str = include_str!("store/schema_v10_released.sql");

#[doc(hidden)]
pub const RELEASED_V12_SQL: &str = include_str!("store/schema_v12_released.sql");

#[doc(hidden)]
pub fn schema_sql_through(version: usize) -> String {
    let mut sql = SCHEMA_STEPS[..version].concat();
    sql.push_str(&format!("PRAGMA user_version = {version};"));
    sql
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, String> {
        let conn = Connection::open(path).map_err(|e| {
            t!(
                "DB를 열 수 없습니다: {path}: {e}",
                path = path.display(),
                e = e
            )
        })?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
        Self::init(conn)
    }

    fn init(mut conn: Connection) -> Result<Self, String> {
        conn.busy_timeout(BUSY_TIMEOUT).map_err(|e| e.to_string())?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")
            .map_err(|e| e.to_string())?;

        let deadline = Instant::now() + BUSY_TIMEOUT;
        let (version, migration_notes) = loop {
            match prepare_schema(&mut conn) {
                Ok(v) => break v,
                Err(e) if is_busy(&e) && Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => return Err(t!("DB를 준비할 수 없습니다: {e}", e = e)),
            }
        };
        if version != SCHEMA_VERSION {
            return Err(t!(
                "DB 스키마 버전 {version}은 이 프로그램({SCHEMA_VERSION})보다 새것입니다.",
                version = version,
                SCHEMA_VERSION = SCHEMA_VERSION
            ));
        }
        let fk: i64 = conn
            .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if fk != 1 {
            return Err(t!("DB를 준비할 수 없습니다: 외래 키 검사가 켜지지 않았습니다.").into());
        }
        Ok(Self {
            conn,
            migration_notes,
        })
    }

    pub fn migration_notes(&self) -> &[String] {
        &self.migration_notes
    }

    pub fn add_node(&self, new: &NewNode) -> Result<Node, String> {
        if !KINDS.contains(&new.kind.as_str()) {
            return Err(t!(
                "알 수 없는 종류입니다: {kind}. 가능한 값: {KINDS}",
                kind = new.kind,
                KINDS = KINDS.join(", ")
            ));
        }
        if new.title.trim().is_empty() {
            return Err(t!("제목이 비어 있습니다.").to_string());
        }
        if let Some(pid) = new.parent_id
            && self.get_node(pid)?.is_none()
        {
            return Err(t!("부모 노드 {pid}이 없습니다.", pid = pid));
        }
        self.conn
            .execute(
                &format!(
                    "INSERT INTO node (parent_id, kind, title, created_at)
                     VALUES (?1, ?2, ?3, {NOW})"
                ),
                params![new.parent_id, new.kind, new.title],
            )
            .map_err(|e| t!("노드를 저장할 수 없습니다: {e}", e = e))?;
        let id = self.conn.last_insert_rowid();
        self.get_node(id)?
            .ok_or_else(|| t!("방금 저장한 노드 {id}을 찾을 수 없습니다.", id = id))
    }

    pub fn get_node(&self, id: i64) -> Result<Option<Node>, String> {
        self.conn
            .query_row(
                &format!("SELECT {NODE_COLUMNS} FROM node WHERE id = ?1"),
                [id],
                row_to_node,
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    pub fn attach_session(
        &self,
        node_id: i64,
        provider: &str,
        session_id: &str,
        cwd: &str,
    ) -> Result<Node, String> {
        let node = self
            .get_node(node_id)?
            .ok_or_else(|| t!("노드 {node_id}이 없습니다.", node_id = node_id))?;
        if let Some(sid) = &node.native_session_id {
            return Err(t!(
                "노드 {node_id}에는 이미 세션이 있습니다: {sid}",
                node_id = node_id,
                sid = sid
            ));
        }
        self.conn
            .execute(
                "UPDATE node SET provider = ?2, native_session_id = ?3, cwd = ?4
                 WHERE id = ?1",
                params![node_id, provider, session_id, cwd],
            )
            .map_err(|e| t!("세션을 저장할 수 없습니다: {e}", e = e))?;
        self.get_node(node_id)?
            .ok_or_else(|| t!("노드 {node_id}을 찾을 수 없습니다.", node_id = node_id))
    }

    pub fn set_provider(&self, node_id: i64, provider: &str) -> Result<bool, String> {
        self.conn
            .execute(
                "UPDATE node SET provider = ?2
                 WHERE id = ?1 AND native_session_id IS NOT NULL AND fork_point IS NULL
                   AND NOT EXISTS (SELECT 1 FROM turn WHERE node_id = ?1)",
                params![node_id, provider],
            )
            .map(|n| n == 1)
            .map_err(|e| t!("노드를 저장할 수 없습니다: {e}", e = e))
    }

    pub fn nodes_by_last_turn(&self) -> Result<Vec<i64>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT node_id FROM turn GROUP BY node_id ORDER BY MAX(id) DESC")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn set_native_session(&self, node_id: i64, session_id: &str) -> Result<(), String> {
        let n = self
            .conn
            .execute(
                "UPDATE node SET native_session_id = ?2
                 WHERE id = ?1 AND native_session_id IS NOT NULL",
                params![node_id, session_id],
            )
            .map_err(|e| t!("노드를 저장할 수 없습니다: {e}", e = e))?;
        if n == 1 {
            Ok(())
        } else {
            Err(t!("노드 {from}에는 세션이 없습니다.", from = node_id))
        }
    }

    pub fn fork_node(
        &self,
        from: i64,
        kind: Option<&str>,
        title: &str,
        at: Option<&str>,
        session_id: &str,
    ) -> Result<Node, String> {
        let src = self
            .get_node(from)?
            .ok_or_else(|| t!("노드 {from}이 없습니다.", from = from))?;
        let (Some(provider), Some(_), Some(cwd)) =
            (&src.provider, &src.native_session_id, &src.cwd)
        else {
            return Err(t!("노드 {from}에는 세션이 없습니다.", from = from));
        };
        let kind = kind.unwrap_or(&src.kind);
        if !KINDS.contains(&kind) {
            return Err(t!(
                "알 수 없는 종류입니다: {kind}. 가능한 값: {KINDS}",
                kind = kind,
                KINDS = KINDS.join(", ")
            ));
        }
        if title.trim().is_empty() {
            return Err(t!("제목이 비어 있습니다.").to_string());
        }
        let point = match at {
            Some(uuid) => {
                if !self
                    .assistant_messages(from)?
                    .iter()
                    .any(|m| m.uuid == uuid)
                {
                    return Err(t!(
                        "노드 {from}의 assistant 메시지 중에 {uuid}이 없습니다. \
                         `dndr session show {from}`으로 확인하십시오.",
                        from = from,
                        uuid = uuid
                    ));
                }
                uuid.to_string()
            }
            None => self.last_assistant_uuid(from)?.ok_or_else(|| {
                t!(
                    "노드 {from}의 세션에 아직 응답이 없어 fork할 수 없습니다.",
                    from = from
                )
            })?,
        };
        self.conn
            .execute(
                &format!(
                    "INSERT INTO node (parent_id, kind, title, provider, native_session_id,
                                       fork_point, cwd, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, {NOW})"
                ),
                params![from, kind, title, provider, session_id, point, cwd],
            )
            .map_err(|e| t!("노드를 저장할 수 없습니다: {e}", e = e))?;
        let id = self.conn.last_insert_rowid();
        self.get_node(id)?
            .ok_or_else(|| t!("방금 저장한 노드 {id}을 찾을 수 없습니다.", id = id))
    }

    pub fn session_started(&self, node_id: i64) -> Result<bool, String> {
        self.conn
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM turn WHERE node_id = ?1)",
                [node_id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())
    }

    pub fn last_assistant_uuid(&self, node_id: i64) -> Result<Option<String>, String> {
        self.conn
            .query_row(
                "SELECT m.uuid FROM assistant_message m JOIN turn t ON t.id = m.turn_id
                 WHERE t.node_id = ?1 ORDER BY m.id DESC LIMIT 1",
                [node_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    pub fn begin_turn(&self, node_id: i64) -> Result<i64, String> {
        self.conn
            .execute(
                &format!("INSERT INTO turn (node_id, started_at) VALUES (?1, {NOW})"),
                [node_id],
            )
            .map_err(|e| t!("턴을 저장할 수 없습니다: {e}", e = e))?;
        let id = self.conn.last_insert_rowid();
        self.conn
            .execute(
                &format!("UPDATE node SET last_used_at = {NOW} WHERE id = ?1"),
                [node_id],
            )
            .map_err(|e| e.to_string())?;
        Ok(id)
    }

    pub fn add_assistant_message(
        &self,
        turn_id: i64,
        uuid: &str,
        preview: &str,
    ) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT OR IGNORE INTO assistant_message (uuid, turn_id, preview) VALUES (?1, ?2, ?3)",
                params![uuid, turn_id, preview],
            )
            .map_err(|e| t!("assistant 메시지를 저장할 수 없습니다: {e}", e = e))?;
        Ok(())
    }

    pub fn end_turn(&self, turn_id: i64, rec: &TurnRecord) -> Result<(), String> {
        self.conn
            .execute(
                &format!(
                    "UPDATE turn SET ended_at = {NOW}, outcome = ?2, is_error = ?3,
                                     cost_usd = ?4, duration_ms = ?5
                     WHERE id = ?1"
                ),
                params![
                    turn_id,
                    rec.outcome,
                    rec.is_error,
                    rec.cost_usd,
                    rec.duration_ms
                ],
            )
            .map_err(|e| t!("턴을 저장할 수 없습니다: {e}", e = e))?;
        Ok(())
    }

    pub fn cut_unrecorded_turns(&self, outcome: &str) -> Result<usize, String> {
        self.conn
            .execute(
                "UPDATE turn SET outcome = ?1, is_error = 1
                 WHERE ended_at IS NOT NULL AND outcome IS NOT ?1
                   AND id IN (SELECT max(id) FROM turn GROUP BY node_id)
                   AND NOT EXISTS (SELECT 1 FROM ledger WHERE ledger.turn_id = turn.id)",
                [outcome],
            )
            .map_err(|e| e.to_string())
    }

    pub fn close_unfinished_turns(&self, outcome: &str) -> Result<usize, String> {
        self.conn
            .execute(
                &format!(
                    "UPDATE turn SET ended_at = {NOW}, outcome = ?1, is_error = 1
                     WHERE ended_at IS NULL"
                ),
                [outcome],
            )
            .map_err(|e| e.to_string())
    }

    pub fn first_turn_epoch(&self, node_id: i64) -> Result<Option<i64>, String> {
        self.conn
            .query_row(
                "SELECT CAST(strftime('%s', min(started_at)) AS INTEGER) FROM turn WHERE node_id = ?1",
                [node_id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())
    }

    pub fn first_turn_day(&self, node_id: i64) -> Result<Option<String>, String> {
        self.conn
            .query_row(
                "SELECT date(min(started_at), 'localtime') FROM turn WHERE node_id = ?1",
                [node_id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())
    }

    pub fn turn_age(&self, turn_id: i64) -> Result<Option<i64>, String> {
        self.conn
            .query_row(
                "SELECT CAST(strftime('%s', 'now') AS INTEGER) - CAST(strftime('%s', ended_at) AS INTEGER)
                 FROM turn WHERE id = ?1",
                [turn_id],
                |r| r.get(0),
            )
            .optional()
            .map(Option::flatten)
            .map_err(|e| e.to_string())
    }

    pub fn message_session(&self, node_id: i64, uuid: &str) -> Result<Option<String>, String> {
        self.conn
            .query_row(
                "SELECT l.session_id FROM assistant_message m
                 JOIN turn t ON t.id = m.turn_id JOIN ledger l ON l.turn_id = t.id
                 WHERE t.node_id = ?1 AND m.uuid = ?2",
                params![node_id, uuid],
                |r| r.get(0),
            )
            .optional()
            .map(Option::flatten)
            .map_err(|e| e.to_string())
    }

    pub fn turns(&self, node_id: i64) -> Result<Vec<Turn>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, node_id, started_at, ended_at, outcome, is_error, cost_usd, duration_ms
                 FROM turn WHERE node_id = ?1 ORDER BY id",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([node_id], |r| {
                Ok(Turn {
                    id: r.get(0)?,
                    node_id: r.get(1)?,
                    started_at: r.get(2)?,
                    ended_at: r.get(3)?,
                    outcome: r.get(4)?,
                    is_error: r.get(5)?,
                    cost_usd: r.get(6)?,
                    duration_ms: r.get(7)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn assistant_messages(&self, node_id: i64) -> Result<Vec<AssistantMessage>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT m.uuid, m.turn_id, m.preview FROM assistant_message m
                 JOIN turn t ON t.id = m.turn_id WHERE t.node_id = ?1 ORDER BY m.id",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([node_id], |r| {
                Ok(AssistantMessage {
                    uuid: r.get(0)?,
                    turn_id: r.get(1)?,
                    preview: r.get(2)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn now(&self) -> Result<String, String> {
        self.conn
            .query_row(&format!("SELECT {NOW}"), [], |r| r.get(0))
            .map_err(|e| e.to_string())
    }

    pub fn add_ledger(&self, e: &NewLedgerEntry) -> Result<i64, String> {
        let files = serde_json::to_string(&e.files).map_err(|e| e.to_string())?;
        let card_actions = serde_json::to_string(&e.card_actions).map_err(|e| e.to_string())?;
        let u = e.usage;
        self.conn
            .execute(
                &format!(
                    "INSERT INTO ledger (requested_at, recorded_at, request, requester, node_id,
                         turn_id, session_id, duration_ms, wall_ms, input_tokens, output_tokens,
                         cache_creation_tokens, cache_read_tokens, cost_usd, files, git_checked,
                         outcome, is_error, result_text, auth, auth_env, cause, cause_ref,
                         card_actions, model, cost_base_usd, cost_base_unread)
                     VALUES (?1, {NOW}, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                             ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26)"
                ),
                params![
                    e.requested_at,
                    e.request,
                    e.requester,
                    e.node_id,
                    e.turn_id,
                    e.session_id,
                    e.duration_ms,
                    e.wall_ms,
                    u.map(|u| u.input_tokens),
                    u.map(|u| u.output_tokens),
                    u.map(|u| u.cache_creation_input_tokens),
                    u.map(|u| u.cache_read_input_tokens),
                    e.cost_usd,
                    files,
                    e.git_checked,
                    e.outcome,
                    e.is_error,
                    e.result_text,
                    e.run.auth,
                    e.run.auth_env,
                    e.run.cause,
                    e.run.cause_ref,
                    card_actions,
                    e.run.model,
                    e.cost_base_usd,
                    e.cost_base_unread,
                ],
            )
            .map_err(|e| t!("작업 대장에 적을 수 없습니다: {e}", e = e))?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn ledger_entry(&self, id: i64) -> Result<Option<LedgerEntry>, String> {
        self.conn
            .query_row(
                &format!("SELECT {LEDGER_COLUMNS} FROM {LEDGER_FROM} WHERE id = ?1"),
                [id],
                row_to_ledger,
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    pub fn ledger_of_node(&self, node_id: i64) -> Result<Vec<LedgerEntry>, String> {
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {LEDGER_COLUMNS} FROM {LEDGER_FROM} WHERE node_id = ?1 ORDER BY id"
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([node_id], row_to_ledger)
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn add_delegation(&self, n: &NewDelegation) -> Result<Delegation, String> {
        let task: String = n
            .message
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(DELEGATION_TASK)
            .collect();
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| e.to_string())?;
        tx.execute(
            &format!(
                "INSERT INTO delegation (from_node, to_node, task, root, depth, report_to, started_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?1, {NOW})"
            ),
            params![n.from_node, n.to_node, task, n.root, n.depth],
        )
        .map_err(|e| t!("맡긴 일을 적지 못했습니다: {e}", e = e))?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "UPDATE delegation SET root = id WHERE id = ?1 AND root IS NULL",
            params![id],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        self.delegation(id)?
            .ok_or_else(|| t!("맡긴 일 {id}을(를) 적었지만 읽지 못했습니다.", id = id))
    }

    pub fn end_delegation(
        &self,
        id: i64,
        ledger_id: Option<i64>,
        denied: &[String],
        up: Option<&str>,
    ) -> Result<(), String> {
        let denied = serde_json::to_string(denied).map_err(|e| e.to_string())?;
        self.conn
            .execute(
                &format!(
                    "UPDATE delegation SET ended_at = {NOW}, ledger_id = ?2, denied = ?3, up_note = ?4,
                         seen_how = CASE WHEN seen_at IS NULL AND report_to IS NULL THEN 'person' ELSE seen_how END,
                         seen_at = CASE WHEN seen_at IS NULL AND report_to IS NULL THEN {NOW} ELSE seen_at END
                     WHERE id = ?1 AND ended_at IS NULL"
                ),
                params![id, ledger_id, denied, up],
            )
            .map(|_| ())
            .map_err(|e| t!("맡긴 일 {id}이 끝난 것을 적지 못했습니다: {e}", id = id, e = e))
    }

    pub fn close_open_delegations(&self) -> Result<usize, String> {
        let ids: Vec<i64> = {
            let mut stmt = self
                .conn
                .prepare("SELECT id FROM delegation WHERE ended_at IS NULL")
                .map_err(|e| e.to_string())?;
            stmt.query_map([], |r| r.get(0))
                .map_err(|e| e.to_string())?
                .collect::<Result<_, _>>()
                .map_err(|e| e.to_string())?
        };
        for id in &ids {
            self.end_delegation(*id, None, &[], None)?;
        }
        Ok(ids.len())
    }

    pub fn delegation(&self, id: i64) -> Result<Option<Delegation>, String> {
        Ok(self.delegation_query("d.id = ?1", params![id, -1])?.pop())
    }

    pub fn delegations_for(&self, node: i64, unseen: bool) -> Result<Vec<Delegation>, String> {
        self.delegation_query(
            "d.report_to = ?1 AND (d.seen_at IS NULL OR NOT ?2)",
            params![node, unseen, -1],
        )
    }

    pub fn delegation_list(&self, recent: u32) -> Result<Vec<Delegation>, String> {
        self.delegation_query(
            "d.ended_at IS NULL OR (d.seen_at IS NULL AND d.report_to IS NOT NULL)
             OR d.id IN (SELECT id FROM delegation ORDER BY id DESC LIMIT ?1)",
            params![i64::from(recent), -1],
        )
    }

    fn delegation_query(
        &self,
        filter: &str,
        args: &[&dyn rusqlite::ToSql],
    ) -> Result<Vec<Delegation>, String> {
        let limit = format!("?{}", args.len());
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT d.id, d.from_node, d.to_node, d.task, coalesce(d.root, d.id), d.report_to, d.started_at,
                        d.ended_at, d.ledger_id, l.outcome, coalesce(l.is_error, 0),
                        coalesce(substr(l.result_text, 1, min({DELEGATION_PREVIEW}, max(0,
                            length(l.result_text) - coalesce(length(d.up_note) + 2, 0)))), ''),
                        d.denied, d.seen_at, d.seen_how, d.continued, d.depth, d.up_note
                 FROM delegation d LEFT JOIN ledger l ON l.id = d.ledger_id
                 WHERE {filter}
                 ORDER BY d.id LIMIT {limit}"
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(args, |r| {
                let ended_at: Option<String> = r.get(7)?;
                let ledger_id: Option<i64> = r.get(8)?;
                let outcome: Option<String> = r.get::<_, Option<String>>(9)?.or_else(|| {
                    (ended_at.is_some() && ledger_id.is_none()).then(|| "daemon_stopped".into())
                });
                let is_error: bool = r.get(10)?;
                let denied: String = r.get(12)?;
                let denied: Vec<String> = serde_json::from_str(&denied).unwrap_or_default();
                let state = match (&ended_at, &outcome) {
                    (None, _) => "running",
                    (Some(_), Some(o)) => delegation_state(o, is_error, &denied),
                    (Some(_), None) => "stopped",
                };
                Ok(Delegation {
                    id: r.get(0)?,
                    from_node: r.get(1)?,
                    to_node: r.get(2)?,
                    task: r.get(3)?,
                    root: r.get(4)?,
                    depth: r.get(16)?,
                    report_to: r.get(5)?,
                    started_at: r.get(6)?,
                    ended_at,
                    ledger_id,
                    outcome,
                    is_error,
                    state: state.into(),
                    result_preview: r.get(11)?,
                    up_note: r.get(17)?,
                    denied,
                    seen_at: r.get(13)?,
                    seen_how: r.get(14)?,
                    continued: r.get(15)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
    }

    pub fn see_delegations(&self, ids: &[i64], how: &str) -> Result<Vec<i64>, String> {
        let mut out = Vec::new();
        for id in ids {
            let n = self
                .conn
                .execute(
                    &format!(
                        "UPDATE delegation SET seen_at = {NOW}, seen_how = ?2
                         WHERE id = ?1 AND seen_at IS NULL"
                    ),
                    params![id, how],
                )
                .map_err(|e| e.to_string())?;
            if n > 0 && !out.contains(id) {
                out.push(*id);
            }
        }
        Ok(out)
    }

    pub fn unsee_delegations(&self, ids: &[i64], how: &str) -> Result<usize, String> {
        let mut n = 0;
        for id in ids {
            n += self
                .conn
                .execute(
                    "UPDATE delegation SET seen_at = NULL, seen_how = NULL WHERE id = ?1 AND seen_how = ?2",
                    params![id, how],
                )
                .map_err(|e| e.to_string())?;
        }
        Ok(n)
    }

    pub fn readdress_delegation(&self, id: i64, to: Option<i64>) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE delegation SET report_to = ?2 WHERE id = ?1 AND seen_at IS NULL",
                params![id, to],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn cancel_delegations(&self, to_nodes: &[i64]) -> Result<Vec<i64>, String> {
        let mut out = Vec::new();
        for node in to_nodes {
            let ids: Vec<i64> = {
                let mut stmt = self
                    .conn
                    .prepare(
                        "SELECT id FROM delegation WHERE to_node = ?1 AND ended_at IS NULL AND seen_at IS NULL",
                    )
                    .map_err(|e| e.to_string())?;
                stmt.query_map(params![node], |r| r.get(0))
                    .map_err(|e| e.to_string())?
                    .collect::<Result<_, _>>()
                    .map_err(|e| e.to_string())?
            };
            out.extend(self.see_delegations(&ids, "cancel")?);
        }
        Ok(out)
    }

    pub fn set_delegation_continued(&self, id: i64, how: &str) -> Result<bool, String> {
        self.conn
            .execute(
                "UPDATE delegation SET continued = ?2 WHERE id = ?1 AND continued IS NULL",
                params![id, how],
            )
            .map(|n| n > 0)
            .map_err(|e| e.to_string())
    }

    /// `false`.
    pub fn undo_delegation_continued(&self, id: i64, how: &str) -> Result<bool, String> {
        self.conn
            .execute(
                "UPDATE delegation SET continued = NULL WHERE id = ?1 AND continued = ?2",
                params![id, how],
            )
            .map(|n| n > 0)
            .map_err(|e| e.to_string())
    }

    pub fn delegation_tree_used(
        &self,
        root: i64,
        cause_ref_prefix: &str,
    ) -> Result<(u32, u32, f64), String> {
        let (count, auto): (u32, u32) = self
            .conn
            .query_row(
                "SELECT count(*), coalesce(sum(continued = 'auto'), 0) FROM delegation
                 WHERE coalesce(root, id) = ?1",
                params![root],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|e| e.to_string())?;
        let cost: f64 = self
            .conn
            .query_row(
                "SELECT coalesce(sum(c.turn_cost), 0) FROM delegation d JOIN ledger_cost c ON c.id = d.ledger_id
                 WHERE coalesce(d.root, d.id) = ?1",
                params![root],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        let more: f64 = self
            .conn
            .query_row(
                "SELECT coalesce(sum(c.turn_cost), 0) FROM ledger JOIN ledger_cost c USING (id)
                 WHERE substr(cause_ref, 1, length(?1)) = ?1",
                params![cause_ref_prefix],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        Ok((count, auto, cost + more))
    }

    pub fn delegation_depth_of(&self, root: i64, node: i64) -> Result<Option<u32>, String> {
        self.conn
            .query_row(
                "SELECT max(depth) FROM (
                     SELECT depth FROM delegation WHERE coalesce(root, id) = ?1 AND to_node = ?2
                     UNION ALL SELECT 1 FROM delegation WHERE id = ?1 AND from_node = ?2)",
                params![root, node],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())
    }

    pub fn ledger_list(
        &self,
        node_id: Option<i64>,
        limit: Option<u32>,
    ) -> Result<(Vec<LedgerSummary>, i64), String> {
        let total: i64 = self
            .conn
            .query_row(
                "SELECT count(*) FROM ledger WHERE ?1 IS NULL OR node_id = ?1",
                [node_id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        let limit = limit.map(i64::from).unwrap_or(-1);
        let mut stmt = self
            .conn
            .prepare(
                "SELECT * FROM (
                     SELECT id, requested_at, requester, node_id, request_type,
                            coalesce(duration_ms, wall_ms),
                            input_tokens + output_tokens + cache_creation_tokens + cache_read_tokens,
                            c.turn_cost, json_array_length(files), outcome, is_error,
                            substr(request, 1, ?3), cause, auth, model, c.cost_guessed
                     FROM ledger JOIN ledger_cost c USING (id) WHERE ?1 IS NULL OR node_id = ?1
                     ORDER BY id DESC LIMIT ?2
                 ) ORDER BY id",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![node_id, limit, PREVIEW_CHARS], |r| {
                Ok(LedgerSummary {
                    id: r.get(0)?,
                    requested_at: r.get(1)?,
                    requester: r.get(2)?,
                    node_id: r.get(3)?,
                    request_type: r.get(4)?,
                    duration_ms: r.get(5)?,
                    tokens: r.get(6)?,
                    cost_usd: r.get(7)?,
                    files: r.get(8)?,
                    outcome: r.get(9)?,
                    is_error: r.get(10)?,
                    request_preview: r.get(11)?,
                    cause: r.get(12)?,
                    auth: r.get(13)?,
                    model: r.get(14)?,
                    cost_guessed: r.get(15)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let rows = rows
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok((rows, total))
    }

    pub fn set_ledger_type(&self, id: i64, request_type: &str) -> Result<LedgerEntry, String> {
        let t = request_type.trim();
        if t.is_empty() {
            return Err(t!("유형이 비어 있습니다.").into());
        }
        let entry = self
            .ledger_entry(id)?
            .ok_or_else(|| t!("작업 대장에 {id}번 줄이 없습니다.", id = id))?;
        if let Some(old) = &entry.request_type {
            return Err(t!(
                "작업 대장 {id}번 줄에는 이미 유형이 있습니다: {old}. 유형은 한 번만 정할 수 있습니다.",
                id = id,
                old = old
            ));
        }
        self.conn
            .execute(
                "UPDATE ledger SET request_type = ?2 WHERE id = ?1",
                params![id, t],
            )
            .map_err(|e| t!("유형을 저장할 수 없습니다: {e}", e = e))?;
        self.ledger_entry(id)?
            .ok_or_else(|| t!("작업 대장에 {id}번 줄이 없습니다.", id = id))
    }

    pub fn ledger_stats(&self) -> Result<Vec<TypeCount>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT request_type, count(*) AS n FROM ledger GROUP BY request_type
                 ORDER BY n DESC, request_type IS NULL, request_type",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(TypeCount {
                    request_type: r.get(0)?,
                    count: r.get(1)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn ledger_between(
        &self,
        since: &str,
        until: &str,
    ) -> Result<Vec<crate::report::LedgerUse>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, node_id, request_type, input_tokens, output_tokens,
                        cache_creation_tokens, cache_read_tokens, c.turn_cost, turn_id IS NOT NULL,
                        c.cost_guessed, cost_base_unread
                 FROM ledger JOIN ledger_cost c USING (id)
                 WHERE date(requested_at, 'localtime') BETWEEN ?1 AND ?2
                 ORDER BY id",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![since, until], |r| {
                Ok(crate::report::LedgerUse {
                    id: r.get(0)?,
                    node_id: r.get(1)?,
                    request_type: r.get(2)?,
                    input_tokens: r.get(3)?,
                    output_tokens: r.get(4)?,
                    cache_creation_tokens: r.get(5)?,
                    cache_read_tokens: r.get(6)?,
                    cost_usd: r.get(7)?,
                    started: r.get(8)?,
                    cost_guessed: r.get(9)?,
                    cost_unread: r.get(10)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn today(&self) -> Result<String, String> {
        self.conn
            .query_row("SELECT date('now', 'localtime')", [], |r| r.get(0))
            .map_err(|e| e.to_string())
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>, String> {
        self.conn
            .query_row("SELECT value FROM setting WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()
            .map_err(|e| e.to_string())
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), String> {
        self.conn
            .execute(
                &format!(
                    "INSERT INTO setting (key, value, updated_at) VALUES (?1, ?2, {NOW})
                     ON CONFLICT (key) DO UPDATE SET value = excluded.value,
                                                     updated_at = excluded.updated_at"
                ),
                params![key, value],
            )
            .map_err(|e| t!("설정을 저장할 수 없습니다: {e}", e = e))?;
        Ok(())
    }

    pub fn setting_keys(&self, prefix: &str) -> Result<Vec<String>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT key FROM setting WHERE substr(key, 1, length(?1)) = ?1 ORDER BY key")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([prefix], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn settings_under(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT key, value FROM setting WHERE substr(key, 1, length(?1)) = ?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([prefix], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn remove_setting(&self, key: &str) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM setting WHERE key = ?1", [key])
            .map_err(|e| t!("설정을 지울 수 없습니다: {e}", e = e))?;
        Ok(())
    }

    pub fn set_service(
        &self,
        name: &str,
        repo: &str,
    ) -> Result<(ServiceRepo, Option<String>), String> {
        let old = self.service(name)?.map(|s| s.repo);
        self.conn
            .execute(
                &format!(
                    "INSERT INTO service (name, repo, created_at, updated_at) VALUES (?1, ?2, {NOW}, {NOW})
                     ON CONFLICT (name) DO UPDATE SET repo = excluded.repo,
                                                      updated_at = excluded.updated_at"
                ),
                params![name, repo],
            )
            .map_err(|e| t!("서비스를 저장할 수 없습니다: {e}", e = e))?;
        let s = self
            .service(name)?
            .ok_or_else(|| t!("방금 저장한 서비스 {name}을 찾을 수 없습니다.", name = name))?;
        Ok((s, old))
    }

    pub fn service(&self, name: &str) -> Result<Option<ServiceRepo>, String> {
        self.conn
            .query_row(
                "SELECT name, repo, created_at, updated_at FROM service WHERE name = ?1",
                [name],
                row_to_service,
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    pub fn services(&self) -> Result<Vec<ServiceRepo>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT name, repo, created_at, updated_at FROM service ORDER BY name")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], row_to_service)
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn worktree(&self, node_id: i64) -> Result<Option<WorktreeRecord>, String> {
        self.conn
            .query_row(
                &format!("SELECT {WORKTREE_COLUMNS} FROM worktree WHERE node_id = ?1"),
                [node_id],
                row_to_worktree,
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    pub fn worktrees(&self) -> Result<Vec<WorktreeRecord>, String> {
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {WORKTREE_COLUMNS} FROM worktree ORDER BY node_id"
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], row_to_worktree)
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn worktrees_of(&self, service: &str) -> Result<Vec<WorktreeRecord>, String> {
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {WORKTREE_COLUMNS} FROM worktree WHERE service = ?1 ORDER BY node_id"
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([service], row_to_worktree)
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn put_worktree(&self, w: &WorktreeRecord) -> Result<Node, String> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| e.to_string())?;
        tx.execute(
            &format!(
                "INSERT INTO worktree (node_id, service, path, branch, base, created_at, git_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, {NOW}, ?6)
                 ON CONFLICT (node_id) DO UPDATE SET service = excluded.service, path = excluded.path,
                     branch = excluded.branch, base = excluded.base, git_id = excluded.git_id"
            ),
            params![w.node_id, w.service, w.path, w.branch, w.base, w.git_id],
        )
        .map_err(|e| t!("worktree를 저장할 수 없습니다: {e}", e = e))?;
        let n = tx
            .execute(
                "UPDATE node SET worktree = ?2 WHERE id = ?1",
                params![w.node_id, w.path],
            )
            .map_err(|e| t!("노드의 worktree를 저장할 수 없습니다: {e}", e = e))?;
        if n != 1 {
            return Err(t!("노드 {node_id}이 없습니다.", node_id = w.node_id));
        }
        tx.commit().map_err(|e| e.to_string())?;
        self.get_node(w.node_id)?
            .ok_or_else(|| t!("노드 {node_id}을 찾을 수 없습니다.", node_id = w.node_id))
    }

    pub fn remove_worktree(&self, node_id: i64) -> Result<(), String> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM worktree WHERE node_id = ?1", [node_id])
            .map_err(|e| e.to_string())?;
        tx.execute("UPDATE node SET worktree = NULL WHERE id = ?1", [node_id])
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    pub fn local_to_utc(&self, text: &str) -> Result<String, String> {
        let t = text.trim().replace('T', " ");
        let bad = || {
            t!(
                "시각을 읽을 수 없습니다: '{text}'. `2026-12-14 09:00`, `09:00`(오늘, 지났으면 내일), `+30m`(지금부터)처럼 씁니다.",
                text = text
            )
        };
        if let Some(rel) = t.strip_prefix('+') {
            let unit = rel.chars().last().ok_or_else(bad)?;
            let n: i64 = rel[..rel.len() - unit.len_utf8()]
                .parse()
                .map_err(|_| bad())?;
            let what = match unit {
                's' => "seconds",
                'm' => "minutes",
                'h' => "hours",
                'd' => "days",
                _ => return Err(bad()),
            };
            if n <= 0 {
                return Err(bad());
            }
            return self
                .conn
                .query_row(
                    &format!("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+{n} {what}')"),
                    [],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string());
        }
        let only_time = t.len() <= 5 && t.contains(':');
        let sql = if only_time {
            "SELECT CASE WHEN time(?1) IS NULL THEN NULL ELSE
                 CASE WHEN datetime(date('now', 'localtime') || ' ' || time(?1)) > datetime('now', 'localtime')
                      THEN strftime('%Y-%m-%dT%H:%M:%fZ', date('now', 'localtime') || ' ' || time(?1), 'utc')
                      ELSE strftime('%Y-%m-%dT%H:%M:%fZ', date('now', 'localtime', '+1 day') || ' ' || time(?1), 'utc')
                 END END"
        } else {
            "SELECT CASE WHEN datetime(?1) IS NULL THEN NULL
                 ELSE strftime('%Y-%m-%dT%H:%M:%fZ', ?1, 'utc') END"
        };
        let v: Option<String> = self
            .conn
            .query_row(sql, [&t], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        v.ok_or_else(bad)
    }

    pub fn add_schedule(&self, n: &NewSchedule) -> Result<Schedule, String> {
        self.conn
            .execute(
                &format!(
                    "INSERT INTO schedule (id, node_id, card, message, next_at, every_minutes, permission_mode,
                         auth, model, max_budget_cents, created_by, created_at, max_runs, expires_at)
                     VALUES (1 + max(
                         (SELECT coalesce(max(id), 0) FROM schedule),
                         (SELECT coalesce(max(schedule_id), 0) FROM ready_run),
                         (SELECT coalesce(max(CAST(value AS INTEGER)), 0) FROM setting
                          WHERE key = '{SCHEDULE_LAST}')),
                         ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, {NOW}, ?11, ?12)"
                ),
                params![
                    n.node_id,
                    n.card,
                    n.message,
                    n.next_at,
                    n.every_minutes,
                    n.permission_mode,
                    n.auth,
                    n.model,
                    n.max_budget_cents,
                    n.created_by,
                    n.max_runs,
                    n.expires_at,
                ],
            )
            .map_err(|e| t!("예약을 저장할 수 없습니다: {e}", e = e))?;
        let id = self.conn.last_insert_rowid();
        self.schedule(id)?
            .ok_or_else(|| t!("예약 {id}을 다시 읽지 못했습니다.", id = id))
    }

    pub fn schedule(&self, id: i64) -> Result<Option<Schedule>, String> {
        self.conn
            .query_row(
                &format!("SELECT {SCHEDULE_COLUMNS} FROM schedule WHERE id = ?1"),
                [id],
                row_to_schedule,
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    pub fn schedules(&self) -> Result<Vec<Schedule>, String> {
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {SCHEDULE_COLUMNS} FROM schedule ORDER BY next_at IS NULL, next_at, id"
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], row_to_schedule)
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn remove_schedule(&self, id: i64) -> Result<(), String> {
        let n = self
            .conn
            .execute("DELETE FROM schedule WHERE id = ?1", [id])
            .map_err(|e| e.to_string())?;
        if n == 0 {
            return Err(t!("예약 {id}이(가) 없습니다.", id = id));
        }
        let last = self
            .setting(SCHEDULE_LAST)?
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(0);
        self.set_setting(SCHEDULE_LAST, &last.max(id).to_string())
    }

    pub fn take_due_schedules(&mut self) -> Result<Vec<Schedule>, String> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;
        tx.execute(
            &format!(
                "UPDATE schedule SET next_at = NULL, off_reason = {EXPIRED}, last_at = {NOW},
                     last_outcome = '돌리지 않음: ' || {EXPIRED}
                 WHERE next_at IS NOT NULL AND expires_at IS NOT NULL AND expires_at <= {NOW}"
            ),
            [],
        )
        .map_err(|e| e.to_string())?;
        let due = {
            let mut stmt = tx
                .prepare(&format!(
                    "SELECT {SCHEDULE_COLUMNS} FROM schedule
                     WHERE next_at IS NOT NULL AND next_at <= {NOW} ORDER BY next_at, id"
                ))
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], row_to_schedule)
                .map_err(|e| e.to_string())?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?
        };
        for s in &due {
            tx.execute(
                "UPDATE schedule SET runs = runs + 1, next_at = CASE WHEN every_minutes IS NULL THEN NULL ELSE
                     strftime('%Y-%m-%dT%H:%M:%fZ', next_at, '+' || (every_minutes * (
                         CAST((julianday('now') - julianday(next_at)) * 1440 AS INTEGER) / every_minutes + 1
                     )) || ' minutes') END
                 WHERE id = ?1",
                [s.id],
            )
            .map_err(|e| e.to_string())?;
            tx.execute(
                &format!(
                    "UPDATE schedule SET next_at = NULL, off_reason = CASE
                         WHEN max_runs IS NOT NULL AND runs >= max_runs THEN '횟수 상한 ' || max_runs || '번에 닿아 껐다'
                         ELSE {EXPIRED} END
                     WHERE id = ?1 AND next_at IS NOT NULL AND (
                         (max_runs IS NOT NULL AND runs >= max_runs)
                         OR (expires_at IS NOT NULL AND next_at >= expires_at))"
                ),
                [s.id],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(due)
    }

    pub fn schedule_ran(
        &self,
        id: i64,
        outcome: &str,
        ledger_id: Option<i64>,
    ) -> Result<(), String> {
        self.conn
            .execute(
                &format!(
                    "UPDATE schedule SET last_at = {NOW},
                         last_outcome = CASE WHEN off_reason IS NULL THEN ?2 ELSE ?2 || ' · ' || off_reason END,
                         last_ledger_id = ?3
                     WHERE id = ?1"
                ),
                params![id, outcome, ledger_id],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn handoff(&self, card: u32) -> Result<Option<Handoff>, String> {
        self.conn
            .query_row(
                &format!("SELECT {HANDOFF_COLUMNS} FROM handoff WHERE card = ?1"),
                [card],
                row_to_handoff,
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    pub fn handoff_from(&self, from_card: u32) -> Result<Option<Handoff>, String> {
        self.conn
            .query_row(
                &format!("SELECT {HANDOFF_COLUMNS} FROM handoff WHERE from_card = ?1"),
                [from_card],
                row_to_handoff,
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    pub fn handoffs(&self) -> Result<Vec<Handoff>, String> {
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {HANDOFF_COLUMNS} FROM handoff ORDER BY card"
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], row_to_handoff)
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn add_handoff(&self, h: &Handoff) -> Result<(), String> {
        self.conn
            .execute(
                &format!(
                    "INSERT INTO handoff (card, from_card, root_card, depth, node_id, state, note, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, {NOW})"
                ),
                params![
                    h.card,
                    h.from_card,
                    h.root_card,
                    h.depth,
                    h.node_id,
                    h.state,
                    h.note
                ],
            )
            .map_err(|e| t!("넘기기를 기록할 수 없습니다: {e}", e = e))?;
        Ok(())
    }

    pub fn set_handoff_state(
        &self,
        card: u32,
        state: &str,
        node_id: Option<i64>,
    ) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE handoff SET state = ?2, node_id = coalesce(?3, node_id) WHERE card = ?1",
                params![card, state, node_id],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn add_ready(&self, n: &NewReadyRun) -> Result<ReadyRun, String> {
        let options = serde_json::to_string(&n.options).map_err(|e| e.to_string())?;
        self.conn
            .execute(
                &format!(
                    "INSERT INTO ready_run (node_id, card, message, options, auth, source, source_ref, schedule_id, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, {NOW})"
                ),
                params![
                    n.node_id,
                    n.card,
                    n.message,
                    options,
                    n.auth,
                    n.source,
                    n.source_ref,
                    n.schedule_id
                ],
            )
            .map_err(|e| t!("시작 기다림을 기록할 수 없습니다: {e}", e = e))?;
        let id = self.conn.last_insert_rowid();
        self.ready(id)?
            .ok_or_else(|| t!("시작 기다림을 다시 읽지 못했습니다.").to_string())
    }

    pub fn ready_never_ran(&self) -> Result<Vec<ReadyRun>, String> {
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {READY_COLUMNS} FROM ready_run
                 WHERE state = 'started' AND ledger_id IS NULL
                   AND decided_at >= strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 day')
                   AND NOT EXISTS (SELECT 1 FROM turn
                       WHERE turn.node_id = ready_run.node_id AND turn.started_at >= ready_run.decided_at)
                   AND NOT EXISTS (SELECT 1 FROM ledger
                       WHERE ledger.node_id = ready_run.node_id AND ledger.recorded_at >= ready_run.decided_at)
                 ORDER BY id"
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], row_to_ready)
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn ready(&self, id: i64) -> Result<Option<ReadyRun>, String> {
        self.conn
            .query_row(
                &format!("SELECT {READY_COLUMNS} FROM ready_run WHERE id = ?1"),
                [id],
                row_to_ready,
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    pub fn ready_list(&self, waiting_only: bool) -> Result<Vec<ReadyRun>, String> {
        let filter = if waiting_only {
            "WHERE state = 'waiting'"
        } else {
            ""
        };
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {READY_COLUMNS} FROM ready_run {filter} ORDER BY id"
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], row_to_ready)
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn decide_ready(&self, id: i64, state: &str, by: &str) -> Result<ReadyRun, String> {
        let n = self
            .conn
            .execute(
                &format!(
                    "UPDATE ready_run SET state = ?2, decided_by = ?3, decided_at = {NOW}
                     WHERE id = ?1 AND state = 'waiting'"
                ),
                params![id, state, by],
            )
            .map_err(|e| e.to_string())?;
        let r = self.ready(id)?;
        match (n, r) {
            (1, Some(r)) => Ok(r),
            (_, None) => Err(t!("시작 기다림 {id}이(가) 없습니다.", id = id)),
            (_, Some(r)) => Err(t!(
                "시작 기다림 {id}은(는) 이미 정해졌습니다({state}, {v}).",
                id = id,
                state = r.state,
                v = r.decided_by.unwrap_or_default()
            )),
        }
    }

    pub fn reopen_ready(&self, id: i64, why: &str) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE ready_run SET state = 'waiting', decided_by = NULL, decided_at = NULL, last_error = ?2
                 WHERE id = ?1",
                params![id, why],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn ready_ran(&self, id: i64, ledger_id: Option<i64>) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE ready_run SET ledger_id = ?2 WHERE id = ?1",
                params![id, ledger_id],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn cost_of_nodes(&self, nodes: &[i64]) -> Result<(f64, u32), String> {
        let (mut sum, mut unknown) = (0.0, 0);
        for n in nodes {
            let (c, u): (f64, u32) = self
                .conn
                .query_row(
                    "SELECT coalesce(sum(c.turn_cost), 0.0),
                            coalesce(sum(c.turn_cost IS NULL AND turn_id IS NOT NULL), 0)
                     FROM ledger JOIN ledger_cost c USING (id) WHERE node_id = ?1",
                    [n],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .map_err(|e| e.to_string())?;
            sum += c;
            unknown += u;
        }
        Ok((sum, unknown))
    }

    pub fn cause_last_day(&self, cause: &str) -> Result<(u32, f64), String> {
        self.conn
            .query_row(
                "SELECT count(*), coalesce(sum(c.turn_cost), 0) FROM ledger JOIN ledger_cost c USING (id) \
                 WHERE cause = ?1 AND requested_at >= strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 day')",
                [cause],
                |r| Ok((r.get::<_, i64>(0)? as u32, r.get(1)?)),
            )
            .map_err(|e| e.to_string())
    }

    pub fn checkpoint(&self) -> Result<(), String> {
        self.conn
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .map_err(|e| e.to_string())
    }

    pub fn set_node_status(&self, id: i64, status: Option<&str>) -> Result<Node, String> {
        let n = self
            .conn
            .execute(
                "UPDATE node SET status = ?2 WHERE id = ?1",
                params![id, status],
            )
            .map_err(|e| e.to_string())?;
        if n == 0 {
            return Err(t!("노드 {id}이(가) 없습니다.", id = id));
        }
        self.get_node(id)?
            .ok_or_else(|| t!("노드 {id}이(가) 없습니다.", id = id))
    }

    pub fn utc_days_ago(&self, days: i64) -> Result<String, String> {
        self.conn
            .query_row(
                "SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?1)",
                [format!("-{days} days")],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())
    }

    pub fn ledger_high_water(&self) -> Result<i64, String> {
        self.conn
            .query_row("SELECT COALESCE(MAX(id), 0) FROM ledger", [], |r| r.get(0))
            .map_err(|e| e.to_string())
    }

    pub fn ledger_requests_since(
        &self,
        days: i64,
        skip: Option<i64>,
    ) -> Result<Vec<String>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT request FROM ledger
                 WHERE requested_at >= strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?1)
                   AND (?2 IS NULL OR node_id <> ?2)
                 ORDER BY id",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![format!("-{days} days"), skip], |r| {
                r.get::<_, String>(0)
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn person_requests_after(
        &self,
        after: i64,
        to: i64,
        skip: &[i64],
        limit: u32,
    ) -> Result<Vec<(i64, i64, String)>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, node_id, request FROM ledger
                 WHERE id > ?1 AND id <= ?2 AND cause = 'person' AND cause_ref IS NULL
                 ORDER BY id DESC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![after, to], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            let r = r.map_err(|e| e.to_string())?;
            if skip.contains(&r.1) || r.2.trim().is_empty() {
                continue;
            }
            out.push(r);
            if out.len() >= limit as usize {
                break;
            }
        }
        Ok(out)
    }

    pub fn person_requests_before(
        &self,
        node_id: i64,
        before: i64,
        limit: u32,
    ) -> Result<Vec<(i64, String)>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, request FROM ledger
                 WHERE node_id = ?1 AND id < ?2 AND cause = 'person' AND cause_ref IS NULL
                   AND TRIM(request) <> ''
                 ORDER BY id DESC LIMIT ?3",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![node_id, before, limit], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn last_person_answer(&self, node_id: i64) -> Result<Option<String>, String> {
        let row = self
            .conn
            .query_row(
                "SELECT cause = 'person' AND cause_ref IS NULL AND is_error = 0
                        AND outcome = 'completed', result_text
                 FROM ledger WHERE node_id = ?1 ORDER BY id DESC LIMIT 1",
                [node_id],
                |r| Ok((r.get::<_, bool>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        Ok(row.filter(|r| r.0).map(|r| r.1))
    }

    pub fn person_sent(&self, node_id: i64) -> Result<bool, String> {
        self.conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM ledger
                 WHERE node_id = ?1 AND cause = 'person' AND cause_ref IS NULL
                   AND outcome <> 'not_started')",
                [node_id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())
    }

    pub fn add_board_op(&self, n: &NewBoardOp<'_>) -> Result<i64, String> {
        self.conn
            .execute(
                &format!(
                    "INSERT INTO board_op (repo, card, kind, body, who, node, today, created_at, state) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, {NOW}, ?8)"
                ),
                rusqlite::params![
                    n.repo,
                    n.card as i64,
                    n.kind,
                    n.body,
                    n.who,
                    n.node,
                    n.today,
                    n.state
                ],
            )
            .map_err(|e| e.to_string())?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn board_ops(&self, repo: &str, states: &[&str]) -> Result<Vec<BoardOp>, String> {
        if states.is_empty() {
            return Ok(Vec::new());
        }
        let marks: Vec<String> = (0..states.len()).map(|i| format!("?{}", i + 2)).collect();
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {BOARD_OP_COLS} FROM board_op WHERE repo = ?1 AND state IN ({}) ORDER BY id",
                marks.join(", ")
            ))
            .map_err(|e| e.to_string())?;
        let args: Vec<&dyn rusqlite::ToSql> = std::iter::once(&repo as &dyn rusqlite::ToSql)
            .chain(states.iter().map(|s| s as &dyn rusqlite::ToSql))
            .collect();
        let rows = stmt
            .query_map(args.as_slice(), board_op_row)
            .map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| e.to_string())
    }

    pub fn prune_board_ops(&self, days: u32) -> Result<usize, String> {
        self.conn
            .execute(
                "DELETE FROM board_op WHERE state IN ('pushed', 'dropped') AND after_done = 0 \
                 AND done_at IS NOT NULL \
                 AND done_at < strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?1)",
                [format!("-{days} days")],
            )
            .map_err(|e| e.to_string())
    }

    pub fn board_op_repos(&self) -> Result<Vec<String>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT repo FROM board_op ORDER BY repo")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| e.to_string())
    }

    pub fn dropped_board_ops(&self, repo: &str, limit: u32) -> Result<Vec<BoardOp>, String> {
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {BOARD_OP_COLS} FROM board_op WHERE repo = ?1 AND state = 'dropped' \
                 ORDER BY id DESC LIMIT ?2"
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(rusqlite::params![repo, limit as i64], board_op_row)
            .map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| e.to_string())
    }

    pub fn board_op(&self, id: i64) -> Result<Option<BoardOp>, String> {
        self.conn
            .query_row(
                &format!("SELECT {BOARD_OP_COLS} FROM board_op WHERE id = ?1"),
                [id],
                board_op_row,
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    pub fn set_board_op_state(
        &self,
        id: i64,
        state: &str,
        note: Option<&str>,
    ) -> Result<(), String> {
        self.conn
            .execute(
                &format!(
                    "UPDATE board_op SET state = ?2, note = COALESCE(?3, note), \
                     done_at = CASE WHEN ?2 IN ('pushed', 'dropped') THEN {NOW} ELSE done_at END \
                     WHERE id = ?1"
                ),
                rusqlite::params![id, state, note],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn set_board_op_commit(&self, id: i64, commit: Option<&str>) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE board_op SET commit_hash = ?2 WHERE id = ?1",
                rusqlite::params![id, commit],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn set_board_op_body(&self, id: i64, card: u32, body: &str) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE board_op SET card = ?2, body = ?3 WHERE id = ?1",
                rusqlite::params![id, card as i64, body],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn set_board_op_after_done(&self, id: i64, on: bool) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE board_op SET after_done = ?2 WHERE id = ?1",
                rusqlite::params![id, on as i64],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn remove_board_op(&self, id: i64) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM board_op WHERE id = ?1", [id])
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn release_turn_ops(&self, node: i64) -> Result<usize, String> {
        self.conn
            .execute(
                "UPDATE board_op SET state = 'pending' WHERE state = 'turn_wait' AND node = ?1",
                [node],
            )
            .map_err(|e| e.to_string())
    }

    pub fn release_all_turn_ops(&self) -> Result<usize, String> {
        self.conn
            .execute(
                "UPDATE board_op SET state = 'pending' WHERE state = 'turn_wait'",
                [],
            )
            .map_err(|e| e.to_string())
    }

    pub fn card_numbers_in_use(
        &self,
        proposal_prefix: &str,
    ) -> Result<std::collections::BTreeSet<u32>, String> {
        let mut out = std::collections::BTreeSet::new();
        for (table, col) in CARD_REF_COLUMNS {
            let mut stmt = self
                .conn
                .prepare(&format!(
                    "SELECT DISTINCT {col} FROM {table} WHERE {col} IS NOT NULL"
                ))
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| r.get::<_, i64>(0))
                .map_err(|e| e.to_string())?;
            for n in rows {
                if let Ok(n) = u32::try_from(n.map_err(|e| e.to_string())?) {
                    out.insert(n);
                }
            }
        }
        for k in self.setting_keys(proposal_prefix)? {
            if let Some(n) = k
                .strip_prefix(proposal_prefix)
                .and_then(|r| r.parse::<u32>().ok())
            {
                out.insert(n);
            }
        }
        Ok(out)
    }

    pub fn renumber_cards(&self, map: &[(u32, u32)], proposal_prefix: &str) -> Result<(), String> {
        let map: Vec<(u32, u32)> = map.iter().copied().filter(|(o, n)| o != n).collect();
        if map.is_empty() {
            return Ok(());
        }
        let olds: std::collections::BTreeSet<u32> = map.iter().map(|(o, _)| *o).collect();
        let news: std::collections::BTreeSet<u32> = map.iter().map(|(_, n)| *n).collect();
        if olds.len() != map.len() || news.len() != map.len() {
            return Err(t!("카드 번호 바꾸기 표에 같은 번호가 두 번 있습니다.").into());
        }
        let used = self.card_numbers_in_use(proposal_prefix)?;
        if let Some(n) = news.iter().find(|n| used.contains(n) && !olds.contains(n)) {
            return Err(t!(
                "카드 {no}을(를) 이 PC에서 이미 가리키는 곳이 있어 번호를 바꾸지 않았습니다.",
                no = format!("{n:03}")
            ));
        }
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| e.to_string())?;
        for (table, col) in CARD_REF_COLUMNS {
            for (o, n) in &map {
                tx.execute(
                    &format!("UPDATE {table} SET {col} = ?2 WHERE {col} = ?1"),
                    params![*o as i64, -(*n as i64)],
                )
                .map_err(|e| e.to_string())?;
            }
            tx.execute(
                &format!("UPDATE {table} SET {col} = -{col} WHERE {col} < 0"),
                [],
            )
            .map_err(|e| e.to_string())?;
        }
        let mut moved = Vec::new();
        for (o, n) in &map {
            let key = format!("{proposal_prefix}{o}");
            let v: Option<String> = tx
                .query_row("SELECT value FROM setting WHERE key = ?1", [&key], |r| {
                    r.get(0)
                })
                .optional()
                .map_err(|e| e.to_string())?;
            if let Some(v) = v {
                tx.execute("DELETE FROM setting WHERE key = ?1", [&key])
                    .map_err(|e| e.to_string())?;
                moved.push((format!("{proposal_prefix}{n}"), v));
            }
        }
        for (key, v) in moved {
            tx.execute(
                &format!("INSERT INTO setting (key, value, updated_at) VALUES (?1, ?2, {NOW})"),
                params![key, v],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())
    }

    pub fn list_nodes(&self) -> Result<Vec<Node>, String> {
        let mut stmt = self
            .conn
            .prepare(&format!("SELECT {NODE_COLUMNS} FROM node ORDER BY id"))
            .map_err(|e| e.to_string())?;
        let rows = stmt.query_map([], row_to_node).map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }
}

const CARD_REF_COLUMNS: [(&str, &str); 5] = [
    ("schedule", "card"),
    ("handoff", "card"),
    ("handoff", "from_card"),
    ("handoff", "root_card"),
    ("ready_run", "card"),
];

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

fn prepare_schema(conn: &mut Connection) -> rusqlite::Result<(i64, Vec<String>)> {
    let _: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;

    conn.execute_batch("PRAGMA foreign_keys = OFF;")?;
    let result = migrate(conn);
    let on = conn.execute_batch("PRAGMA foreign_keys = ON;");
    let out = result?;
    on?;
    Ok(out)
}

fn migrate(conn: &mut Connection) -> rusqlite::Result<(i64, Vec<String>)> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    match version {
        0..SCHEMA_VERSION => {
            for step in &SCHEMA_STEPS[version as usize..] {
                tx.execute_batch(step)?;
            }
            tx.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION};"))?;
            let notes = if version > 0 {
                foreign_key_notes(&tx)?
            } else {
                Vec::new()
            };
            tx.commit()?;
            Ok((SCHEMA_VERSION, notes))
        }
        SCHEMA_VERSION => {
            tx.commit()?;
            Ok((version, Vec::new()))
        }
        v => Ok((v, Vec::new())),
    }
}

fn foreign_key_notes(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare("PRAGMA foreign_key_check")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<i64>>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    let mut found: std::collections::BTreeMap<(String, String), Vec<String>> = Default::default();
    for row in rows {
        let (table, rowid, parent) = row?;
        let id = rowid.map_or_else(|| "?".to_string(), |n| n.to_string());
        found.entry((table, parent)).or_default().push(id);
    }
    Ok(found
        .into_iter()
        .map(|((table, parent), ids)| {
            t!("{table} 줄 {ids_len}개가 {parent}에 없는 줄을 가리킨다(rowid {ids}). 줄은 그대로 두었다.", table = table, ids_len = ids.len(), parent = parent, ids = ids.join(", "))
        })
        .collect())
}

fn is_busy(e: &rusqlite::Error) -> bool {
    matches!(
        e.sqlite_error_code(),
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
    )
}

fn row_to_ledger(r: &Row<'_>) -> rusqlite::Result<LedgerEntry> {
    let tokens: [Option<i64>; 4] = [r.get(11)?, r.get(12)?, r.get(13)?, r.get(14)?];
    let usage = match tokens {
        [Some(i), Some(o), Some(cw), Some(cr)] => Some(Usage {
            input_tokens: i,
            output_tokens: o,
            cache_creation_input_tokens: cw,
            cache_read_input_tokens: cr,
        }),
        _ => None,
    };
    let files: String = r.get(16)?;
    let files = serde_json::from_str(&files).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(16, rusqlite::types::Type::Text, Box::new(e))
    })?;
    Ok(LedgerEntry {
        id: r.get(0)?,
        requested_at: r.get(1)?,
        recorded_at: r.get(2)?,
        request: r.get(3)?,
        requester: r.get(4)?,
        node_id: r.get(5)?,
        turn_id: r.get(6)?,
        session_id: r.get(7)?,
        request_type: r.get(8)?,
        duration_ms: r.get(9)?,
        wall_ms: r.get(10)?,
        usage,
        cost_usd: r.get(15)?,
        cost_session_usd: r.get(27)?,
        cost_guessed: r.get(28)?,
        cost_unread: r.get(29)?,
        files,
        git_checked: r.get(17)?,
        outcome: r.get(18)?,
        is_error: r.get(19)?,
        result_text: crate::paths::without_claude_paths(&r.get::<_, String>(20)?),
        run: LedgerRun {
            auth: r.get(21)?,
            auth_env: r.get(22)?,
            cause: r.get(23)?,
            cause_ref: r.get(24)?,
            model: r.get(26)?,
        },
        card_actions: {
            let t: String = r.get(25)?;
            serde_json::from_str(&t).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    25,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })?
        },
    })
}

const WORKTREE_COLUMNS: &str = "node_id, service, path, branch, base, created_at, git_id";

fn row_to_service(r: &Row<'_>) -> rusqlite::Result<ServiceRepo> {
    Ok(ServiceRepo {
        name: r.get(0)?,
        repo: r.get(1)?,
        created_at: r.get(2)?,
        updated_at: r.get(3)?,
    })
}

fn row_to_worktree(r: &Row<'_>) -> rusqlite::Result<WorktreeRecord> {
    Ok(WorktreeRecord {
        node_id: r.get(0)?,
        service: r.get(1)?,
        path: r.get(2)?,
        branch: r.get(3)?,
        base: r.get(4)?,
        created_at: r.get(5)?,
        git_id: r.get(6)?,
    })
}

fn row_to_node(r: &Row<'_>) -> rusqlite::Result<Node> {
    Ok(Node {
        id: r.get(0)?,
        parent_id: r.get(1)?,
        kind: r.get(2)?,
        title: r.get(3)?,
        provider: r.get(4)?,
        native_session_id: r.get(5)?,
        fork_point: r.get(6)?,
        cwd: r.get(7)?,
        worktree: r.get(8)?,
        stage: r.get(9)?,
        status: r.get(10)?,
        created_at: r.get(11)?,
        last_used_at: r.get(12)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new(parent_id: Option<i64>, kind: &str, title: &str) -> NewNode {
        NewNode {
            parent_id,
            kind: kind.into(),
            title: title.into(),
        }
    }

    #[test]
    fn 노드를_추가하고_목록을_본다() {
        let s = Store::open_in_memory().unwrap();
        let a = s.add_node(&new(None, "company", "회사 A")).unwrap();
        let b = s
            .add_node(&new(Some(a.id), "service", "결제 서비스"))
            .unwrap();
        assert_eq!(b.parent_id, Some(a.id));
        let list = s.list_nodes().unwrap();
        assert_eq!(list, vec![a, b]);
    }

    #[test]
    fn 잘못된_종류와_빈_제목과_없는_부모를_거부한다() {
        let s = Store::open_in_memory().unwrap();
        assert!(s.add_node(&new(None, "team", "x")).is_err());
        assert!(s.add_node(&new(None, "company", "  ")).is_err());
        assert!(s.add_node(&new(Some(42), "card", "x")).is_err());
        assert!(s.list_nodes().unwrap().is_empty());
    }

    fn turn_with(s: &Store, node: i64, uuids: &[&str]) -> i64 {
        let t = s.begin_turn(node).unwrap();
        for u in uuids {
            s.add_assistant_message(t, u, &format!("미리보기 {u}"))
                .unwrap();
        }
        s.end_turn(
            t,
            &TurnRecord {
                outcome: "completed".into(),
                is_error: false,
                cost_usd: Some(0.001),
                duration_ms: Some(10),
            },
        )
        .unwrap();
        t
    }

    #[test]
    fn 세션을_붙이고_fork한다() {
        let s = Store::open_in_memory().unwrap();
        let a = s.add_node(&new(None, "feature", "기능 A")).unwrap();
        let cwd = r"C:\작업 폴더\가";
        let a = s.attach_session(a.id, "claude", "S1", cwd).unwrap();
        assert_eq!(a.native_session_id.as_deref(), Some("S1"));
        assert_eq!(a.cwd.as_deref(), Some(cwd));
        assert_eq!(a.worktree, None);
        assert!(
            s.attach_session(a.id, "claude", "S2", cwd).is_err(),
            "두 번 붙이기"
        );
        assert!(!s.session_started(a.id).unwrap());

        assert!(s.fork_node(a.id, None, "자식", None, "C0").is_err());

        let t1 = turn_with(&s, a.id, &["U1", "U2"]);
        turn_with(&s, a.id, &["U3"]);
        assert!(s.session_started(a.id).unwrap());
        assert_eq!(s.last_assistant_uuid(a.id).unwrap().as_deref(), Some("U3"));
        assert_eq!(s.assistant_messages(a.id).unwrap()[1].turn_id, t1);

        let c = s.fork_node(a.id, None, "끝 자식", None, "C1").unwrap();
        assert_eq!(c.parent_id, Some(a.id));
        assert_eq!(c.kind, "feature");
        assert_eq!(c.provider.as_deref(), Some("claude"));
        assert_eq!(c.native_session_id.as_deref(), Some("C1"));
        assert_eq!(c.fork_point.as_deref(), Some("U3"));
        assert_eq!(c.cwd.as_deref(), Some(cwd));
        assert_eq!(c.worktree, None);
        assert!(!s.session_started(c.id).unwrap());

        let m = s
            .fork_node(a.id, Some("request"), "중간 자식", Some("U1"), "C2")
            .unwrap();
        assert_eq!(m.fork_point.as_deref(), Some("U1"));
        assert_eq!(m.kind, "request");

        assert!(
            s.fork_node(a.id, None, "x", Some("없는 uuid"), "C3")
                .is_err()
        );
        assert!(s.fork_node(99, None, "x", None, "C3").is_err());
        let b = s.add_node(&new(None, "card", "세션 없음")).unwrap();
        assert!(s.fork_node(b.id, None, "x", None, "C3").is_err());
        assert!(s.fork_node(a.id, None, " ", None, "C3").is_err());
        assert!(s.fork_node(a.id, Some("team"), "x", None, "C3").is_err());
    }

    #[test]
    fn 끝나지_않은_턴을_닫는다() {
        let s = Store::open_in_memory().unwrap();
        let a = s.add_node(&new(None, "card", "카드")).unwrap();
        s.attach_session(a.id, "claude", "S1", r"C:\x").unwrap();
        let t = s.begin_turn(a.id).unwrap();
        assert_eq!(s.close_unfinished_turns("daemon_stopped").unwrap(), 1);
        let turns = s.turns(a.id).unwrap();
        assert_eq!(turns[0].id, t);
        assert_eq!(turns[0].outcome.as_deref(), Some("daemon_stopped"));
        assert_eq!(turns[0].is_error, Some(true));
        assert!(s.get_node(a.id).unwrap().unwrap().last_used_at.is_some());
    }

    #[test]
    fn 일판_db는_마지막_판으로_올라간다() {
        let tmp = crate::scratch::Scratch::new("스키마 일판");
        let dir = tmp.to_path_buf();
        let path = dir.join("일판.db");
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(&format!(
                "{SCHEMA_V1} PRAGMA user_version = 1;
                 INSERT INTO node (kind, title, created_at) VALUES ('company', '옛 회사', 'x');"
            ))
            .unwrap();
        }
        let s = Store::open(&path).unwrap();
        assert_eq!(s.list_nodes().unwrap()[0].title, "옛 회사");
        assert!(s.turns(1).unwrap().is_empty());
        assert_eq!(s.list_nodes().unwrap()[0].cwd, None);
        let v: i64 = s
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, SCHEMA_VERSION);
        drop(s);
    }

    #[test]
    fn 이판_db는_올라가며_작업_폴더를_cwd로_옮긴다() {
        let tmp = crate::scratch::Scratch::new("스키마 이판");
        let dir = tmp.to_path_buf();
        let path = dir.join("이판 노드.db");
        let cwd = r"C:\Users\사용자\작업 폴더\서비스 가";
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(&format!(
                "{SCHEMA_V1} {SCHEMA_V2} PRAGMA user_version = 2;
                 INSERT INTO node (kind, title, created_at) VALUES ('company', '세션 없음', 'x');
                 INSERT INTO node (kind, title, provider, native_session_id, worktree, created_at)
                     VALUES ('card', '세션 있음', 'claude', 'S1', '{cwd}', 'x');
                 INSERT INTO node (parent_id, kind, title, provider, native_session_id,
                                   fork_point, worktree, created_at)
                     VALUES (2, 'card', '자식', 'claude', 'C1', 'U1', '{cwd}', 'x');
                 INSERT INTO turn (node_id, started_at) VALUES (2, 'x');
                 INSERT INTO assistant_message (uuid, turn_id, preview) VALUES ('U1', 1, '사과');"
            ))
            .unwrap();
        }
        let s = Store::open(&path).unwrap();
        let v: i64 = s
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, SCHEMA_VERSION);
        let nodes = s.list_nodes().unwrap();
        assert_eq!(nodes.len(), 3);
        assert_eq!(nodes[0].cwd, None);
        assert_eq!(nodes[0].worktree, None);
        for n in &nodes[1..] {
            assert_eq!(n.cwd.as_deref(), Some(cwd), "{n:?}");
            assert_eq!(n.worktree, None, "{n:?}");
        }
        assert_eq!(nodes[2].fork_point.as_deref(), Some("U1"));
        assert!(s.session_started(2).unwrap());
        assert_eq!(s.last_assistant_uuid(2).unwrap().as_deref(), Some("U1"));
        let f = s.fork_node(2, None, "새 자식", None, "C2").unwrap();
        assert_eq!(f.cwd.as_deref(), Some(cwd));
        drop(s);
        let s = Store::open(&path).unwrap();
        assert_eq!(s.list_nodes().unwrap()[1].cwd.as_deref(), Some(cwd));
        drop(s);
    }

    #[test]
    fn 빈_db를_여러_연결이_동시에_열어도_스키마는_한_번만_만들어진다() {
        let tmp = crate::scratch::Scratch::new("동시 열기");
        let dir = tmp.to_path_buf();
        let path = dir.join("동시 열기.db");
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let (path, barrier) = (path.clone(), barrier.clone());
                std::thread::spawn(move || {
                    barrier.wait();
                    Store::open(&path).map(|_| ())
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap().expect("동시에 열기 실패");
        }
        let s = Store::open(&path).unwrap();
        s.add_node(&new(None, "company", "동시 열기 뒤")).unwrap();
        assert_eq!(s.list_nodes().unwrap().len(), 1);
        drop(s);
    }

    fn ledger_row(node_id: i64, request: &str) -> NewLedgerEntry {
        NewLedgerEntry {
            requested_at: "2026-12-13T00:00:00.000Z".into(),
            request: request.into(),
            requester: "사용자 이름".into(),
            node_id,
            turn_id: None,
            session_id: Some("S1".into()),
            duration_ms: Some(2760),
            wall_ms: 3100,
            usage: Some(Usage {
                input_tokens: 4,
                output_tokens: 130,
                cache_creation_input_tokens: 19665,
                cache_read_input_tokens: 5049,
            }),
            cost_usd: Some(0.004),
            cost_base_usd: Some(0.0),
            cost_base_unread: false,
            files: vec![
                TouchedFile {
                    path: r"메모\새 파일.txt".into(),
                    tool: true,
                    git: true,
                },
                TouchedFile {
                    path: r"C:\밖의 폴더\가.txt".into(),
                    tool: true,
                    git: false,
                },
            ],
            git_checked: true,
            outcome: "completed".into(),
            is_error: false,
            result_text: "끝".into(),
            run: Default::default(),
            card_actions: Vec::new(),
        }
    }

    fn ledger_store() -> (Store, i64) {
        let s = Store::open_in_memory().unwrap();
        let n = s.add_node(&new(None, "card", "대장 카드")).unwrap();
        (s, n.id)
    }

    #[test]
    fn 보고의_대장_날짜는_지역_날짜이고_저장은_utc다() {
        use crate::clock::{local_offset, local_today, parse_utc};
        let (s, n) = ledger_store();
        let today = local_today().unwrap();
        let wall = parse_utc(&format!("{today}T00:30:00Z")).unwrap();
        let mut at = wall;
        for _ in 0..2 {
            at = wall - local_offset(at).unwrap();
        }
        let utc = |u: i64| -> String {
            s.conn
                .query_row(
                    "SELECT strftime('%Y-%m-%dT%H:%M:%fZ', ?1, 'unixepoch')",
                    [u],
                    |r| r.get(0),
                )
                .unwrap()
        };
        let stored = utc(at);
        let mut row = ledger_row(n, "자정 언저리");
        row.requested_at = stored.clone();
        let id = s.add_ledger(&row).unwrap();
        assert_eq!(s.ledger_entry(id).unwrap().unwrap().requested_at, stored);
        assert!(stored.ends_with('Z'), "{stored}");
        let ids = |d: &str| -> Vec<i64> {
            s.ledger_between(d, d)
                .unwrap()
                .iter()
                .map(|u| u.id)
                .collect()
        };
        assert_eq!(ids(&today), [id], "{stored}");
        let utc_day = &stored[..10];
        if utc_day != today {
            assert!(ids(utc_day).is_empty(), "{stored}");
        }
        assert_eq!(s.ledger_entry(id).unwrap().unwrap().requested_at, stored);
    }

    #[test]
    fn 대장에_적고_읽고_목록과_집계를_본다() {
        let (s, n) = ledger_store();
        let other = s.add_node(&new(None, "card", "다른 카드")).unwrap().id;
        let long = format!("줄바꿈\n과 \"따옴표\" {}", "가".repeat(100));
        let a = s.add_ledger(&ledger_row(n, &long)).unwrap();
        let mut no_turn = ledger_row(other, "띄우지 못한 요청");
        no_turn.usage = None;
        no_turn.duration_ms = None;
        no_turn.files = vec![];
        no_turn.git_checked = false;
        no_turn.outcome = "not_started".into();
        no_turn.is_error = true;
        let b = s.add_ledger(&no_turn).unwrap();
        let c = s.add_ledger(&ledger_row(n, "셋째")).unwrap();

        let e = s.ledger_entry(a).unwrap().unwrap();
        assert_eq!(e.request, long);
        assert_eq!(e.requester, "사용자 이름");
        assert_eq!(e.node_id, n);
        assert_eq!(e.request_type, None);
        assert_eq!(e.usage.unwrap().total(), 4 + 130 + 19665 + 5049);
        assert_eq!(e.files, ledger_row(n, "").files);
        assert!(!e.recorded_at.is_empty());
        assert_eq!(s.ledger_entry(999).unwrap(), None);
        let e = s.ledger_entry(b).unwrap().unwrap();
        assert_eq!((e.usage, e.duration_ms), (None, None));

        let (all, total) = s.ledger_list(None, None).unwrap();
        assert_eq!(total, 3);
        assert_eq!(all.iter().map(|r| r.id).collect::<Vec<_>>(), [a, b, c]);
        assert_eq!(
            all[0].request_preview.chars().count(),
            PREVIEW_CHARS as usize
        );
        assert_eq!(all[0].files, 2);
        assert_eq!(all[0].duration_ms, 2760);
        assert_eq!(all[1].duration_ms, 3100, "에이전트 값이 없으면 잰 값");
        assert_eq!(all[1].tokens, None);
        let (mine, total) = s.ledger_list(Some(n), None).unwrap();
        assert_eq!((mine.len(), total), (2, 2));
        let (last, total) = s.ledger_list(None, Some(1)).unwrap();
        assert_eq!((last[0].id, total), (c, 3), "limit은 마지막 줄들");

        assert!(s.set_ledger_type(a, "  ").is_err());
        assert!(s.set_ledger_type(999, "문의").is_err());
        let e = s.set_ledger_type(a, " 문의 ").unwrap();
        assert_eq!(e.request_type.as_deref(), Some("문의"));
        let err = s.set_ledger_type(a, "버그").unwrap_err();
        assert!(err.contains("이미 유형이 있습니다"), "{err}");
        s.set_ledger_type(c, "문의").unwrap();
        s.set_ledger_type(b, "버그").unwrap();
        let e = s.ledger_entry(c).unwrap().unwrap();
        assert_eq!(
            (e.request.as_str(), e.files),
            ("셋째", ledger_row(n, "").files)
        );

        let stats = s.ledger_stats().unwrap();
        assert_eq!(
            stats,
            vec![
                TypeCount {
                    request_type: Some("문의".into()),
                    count: 2
                },
                TypeCount {
                    request_type: Some("버그".into()),
                    count: 1
                },
            ]
        );
        s.add_ledger(&ledger_row(n, "넷째")).unwrap();
        assert!(s.ledger_stats().unwrap().contains(&TypeCount {
            request_type: None,
            count: 1
        }));
    }

    fn sql_err(s: &Store, sql: &str) -> String {
        match s.conn.execute_batch(sql) {
            Ok(()) => panic!("거절돼야 합니다: {sql}"),
            Err(e) => e.to_string(),
        }
    }

    #[test]
    fn 대장은_지울_수_없고_덮어쓸_수_없다() {
        let (s, n) = ledger_store();
        let a = s.add_ledger(&ledger_row(n, "첫째")).unwrap();
        s.add_ledger(&ledger_row(n, "둘째")).unwrap();
        for sql in [
            format!("DELETE FROM ledger WHERE id = {a}"),
            "DELETE FROM ledger".to_string(),
            format!(
                "INSERT OR REPLACE INTO ledger (id, requested_at, recorded_at, request, requester,
                     node_id, wall_ms, files, git_checked, outcome, is_error, result_text)
                 VALUES ({a}, 'x', 'x', '바꿔치기', '누군가', {n}, 0, '[]', 0, 'x', 0, '')"
            ),
            format!(
                "REPLACE INTO ledger (id, requested_at, recorded_at, request, requester,
                     node_id, wall_ms, files, git_checked, outcome, is_error, result_text)
                 VALUES ({a}, 'x', 'x', '바꿔치기', '누군가', {n}, 0, '[]', 0, 'x', 0, '')"
            ),
        ] {
            let e = sql_err(&s, &sql);
            assert!(e.contains("작업 대장은 추가만 합니다"), "{sql}: {e}");
        }
        assert_eq!(s.ledger_list(None, None).unwrap().1, 2);
        assert_eq!(s.ledger_entry(a).unwrap().unwrap().request, "첫째");
        sql_err(&s, &format!("DELETE FROM node WHERE id = {n}"));
        s.add_ledger(&ledger_row(n, "셋째")).unwrap();
    }

    #[test]
    fn 대장은_유형_칸_말고는_어느_칸도_고칠_수_없다() {
        let (s, n) = ledger_store();
        let n2 = s.add_node(&new(None, "card", "다른 카드")).unwrap().id;
        let t1 = s.begin_turn(n).unwrap();
        let t2 = s.begin_turn(n).unwrap();
        let mut row = ledger_row(n, "첫째");
        row.turn_id = Some(t1);
        row.run = LedgerRun {
            auth: Some("api_key".into()),
            auth_env: Some("ANTHROPIC_API_KEY".into()),
            cause: "schedule".into(),
            cause_ref: Some("예약 1".into()),
            model: Some("claude-haiku-4-5".into()),
        };
        let a = s.add_ledger(&row).unwrap();
        let mut stmt = s
            .conn
            .prepare("SELECT name FROM pragma_table_info('ledger')")
            .unwrap();
        let cols: Vec<String> = stmt
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        drop(stmt);
        assert_eq!(cols.len(), 29, "{cols:?}");
        let before = s.ledger_entry(a).unwrap().unwrap();
        for c in cols.iter().filter(|c| *c != "request_type") {
            let other = match c.as_str() {
                "files" => "'[]'".to_string(),
                "card_actions" => "'[\"바뀜\"]'".to_string(),
                "id" => "id + 100".to_string(),
                "git_checked" | "is_error" | "cost_base_unread" => format!("1 - {c}"),
                "node_id" => format!("{n2}"),
                "turn_id" => format!("{t2}"),
                _ => format!("{c} || '바뀜'"),
            };
            for value in [other.clone(), "NULL".to_string()] {
                let sql = format!("UPDATE ledger SET {c} = {value} WHERE id = {a}");
                let e = sql_err(&s, &sql);
                assert!(
                    e.contains("작업 대장은 추가만 합니다")
                        || e.contains("constraint")
                        || e.contains("datatype mismatch"),
                    "{sql}: {e}"
                );
            }
            {
                let sql = format!(
                    "UPDATE ledger SET request_type = '문의', {c} = {other} WHERE id = {a}"
                );
                let e = sql_err(&s, &sql);
                assert!(e.contains("작업 대장은 추가만 합니다"), "{sql}: {e}");
            }
        }
        assert_eq!(s.ledger_entry(a).unwrap().unwrap(), before);

        s.conn
            .execute_batch(&format!(
                "UPDATE ledger SET request_type = '문의' WHERE id = {a}"
            ))
            .unwrap();
        for value in ["'버그'", "NULL", "'문의'"] {
            let sql = format!("UPDATE ledger SET request_type = {value} WHERE id = {a}");
            let e = sql_err(&s, &sql);
            assert!(e.contains("작업 대장은 추가만 합니다"), "{sql}: {e}");
        }
        let b = s.add_ledger(&ledger_row(n, "둘째")).unwrap();
        sql_err(
            &s,
            &format!("UPDATE ledger SET request_type = '  ' WHERE id = {b}"),
        );
        sql_err(
            &s,
            &format!("UPDATE ledger SET request_type = NULL WHERE id = {b}"),
        );
        let after = s.ledger_entry(a).unwrap().unwrap();
        assert_eq!(after.request_type.as_deref(), Some("문의"));
        assert_eq!(
            LedgerEntry {
                request_type: None,
                ..after
            },
            before
        );
    }

    #[test]
    fn 삼판_db는_마지막_판으로_올라가며_빈_대장이_생긴다() {
        let tmp = crate::scratch::Scratch::new("스키마 삼판");
        let dir = tmp.to_path_buf();
        let path = dir.join("삼판 노드.db");
        let cwd = r"C:\Users\사용자\작업 폴더\서비스 가";
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(&format!(
                "{SCHEMA_V1} {SCHEMA_V2} {SCHEMA_V3} PRAGMA user_version = 3;
                 INSERT INTO node (kind, title, provider, native_session_id, cwd, created_at)
                     VALUES ('card', '세션 있음', 'claude', 'S1', '{cwd}', 'x');
                 INSERT INTO turn (node_id, started_at, outcome) VALUES (1, 'x', 'completed');
                 INSERT INTO assistant_message (uuid, turn_id, preview) VALUES ('U1', 1, '사과');"
            ))
            .unwrap();
        }
        let s = Store::open(&path).unwrap();
        let v: i64 = s
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, SCHEMA_VERSION);
        let node = s.get_node(1).unwrap().unwrap();
        assert_eq!(node.cwd.as_deref(), Some(cwd));
        assert_eq!(s.turns(1).unwrap()[0].outcome.as_deref(), Some("completed"));
        assert_eq!(s.last_assistant_uuid(1).unwrap().as_deref(), Some("U1"));
        assert_eq!(s.ledger_list(None, None).unwrap(), (vec![], 0));
        let mut row = ledger_row(1, "올린 뒤 첫 요청");
        row.turn_id = Some(1);
        let id = s.add_ledger(&row).unwrap();
        drop(s);

        let s = Store::open(&path).unwrap();
        assert_eq!(
            s.ledger_entry(id).unwrap().unwrap().request,
            "올린 뒤 첫 요청"
        );
        let triggers: i64 = s
            .conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'trigger' AND tbl_name = 'ledger'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(triggers, 3);
        sql_err(&s, "DELETE FROM ledger");
        drop(s);

        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(&format!("PRAGMA user_version = {};", SCHEMA_VERSION + 1))
                .unwrap();
        }
        assert!(Store::open(&path).is_err());
    }

    fn raw_insert(c: &Connection, id: &str, request: &str) -> rusqlite::Result<()> {
        c.execute_batch(&format!(
            "INSERT INTO ledger (id, requested_at, recorded_at, request, requester,
                 node_id, wall_ms, files, git_checked, outcome, is_error, result_text)
             VALUES ({id}, 'x', 'x', '{request}', '누군가', 1, 0, '[]', 0, 'x', 0, '')"
        ))
    }

    #[test]
    fn 칠판_db는_팔판으로_올라가며_옛_줄은_사람이_보낸_것이다() {
        let frozen: String = RELEASED_V7_SQL
            .lines()
            .filter(|l| !l.starts_with("--"))
            .map(|l| format!("{l}\n"))
            .collect();
        assert_eq!(
            frozen.trim_end(),
            schema_sql_through(7).trim_end(),
            "내보낸 7판까지의 스키마 상수가 바뀌었다(새 표는 다음 판에 넣는다)"
        );
        let tmp = crate::scratch::Scratch::new("스키마 칠판");
        let dir = tmp.to_path_buf();
        let path = dir.join(crate::paths::native(r"데이터 폴더\칠판 노드.db"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let before = {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(&format!(
                "{RELEASED_V7_SQL} INSERT INTO node (kind, title, created_at) VALUES ('card', '카드', 'x');"
            ))
            .unwrap();
            raw_insert(&c, "NULL", "칠판 요청").unwrap();
            assert!(c.execute_batch("SELECT 1 FROM schedule").is_err());
            ledger_rows_json(&c)
        };
        let s = Store::open(&path).unwrap();
        assert_eq!(ledger_rows_json(&s.conn), before);
        let fresh = Store::open_in_memory().unwrap();
        assert_eq!(schema_objects(&s.conn), schema_objects(&fresh.conn));
        let names: Vec<String> = schema_objects(&s.conn).into_iter().map(|o| o.1).collect();
        for t in ["schedule", "handoff", "ready_run"] {
            assert!(names.iter().any(|n| n == t), "{t}: {names:?}");
        }
        s.conn.execute_batch("SELECT 1 FROM ready_run").unwrap();
        let e = s.ledger_entry(1).unwrap().unwrap();
        assert_eq!(e.run, LedgerRun::default());
        assert_eq!(e.run.cause, "person");
        assert_eq!(s.ledger_list(None, None).unwrap().0[0].cause, "person");
        for sql in [
            "UPDATE ledger SET cause = 'schedule' WHERE id = 1",
            "UPDATE ledger SET auth = 'login' WHERE id = 1",
            "UPDATE ledger SET auth_env = 'X' WHERE id = 1",
            "UPDATE ledger SET cause_ref = 'X' WHERE id = 1",
        ] {
            let e = sql_err(&s, sql);
            assert!(e.contains("작업 대장은 추가만 합니다"), "{sql}: {e}");
        }
        let mut row = ledger_row(1, "x");
        row.run.cause = "누군가".into();
        assert!(s.add_ledger(&row).is_err());
        drop(s);
    }

    #[test]
    fn 팔판_db는_구판으로_올라가며_옛_줄의_카드_기록은_비어_있다() {
        let frozen: String = RELEASED_V8_SQL
            .lines()
            .filter(|l| !l.starts_with("--"))
            .map(|l| format!("{l}\n"))
            .collect();
        assert_eq!(
            frozen.trim_end(),
            schema_sql_through(8).trim_end(),
            "내보낸 8판까지의 스키마 상수가 바뀌었다(새 칸은 다음 판에 넣는다)"
        );
        let tmp = crate::scratch::Scratch::new("스키마 팔판");
        let dir = tmp.to_path_buf();
        let path = dir.join(crate::paths::native(r"데이터 폴더\팔판 노드.db"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let before = {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(&format!(
                "{RELEASED_V8_SQL} INSERT INTO node (kind, title, created_at) VALUES ('card', '카드', 'x');"
            ))
            .unwrap();
            raw_insert(&c, "NULL", "팔판 요청").unwrap();
            ledger_rows_json(&c)
        };
        let s = Store::open(&path).unwrap();
        assert_eq!(ledger_rows_json(&s.conn), before);
        let fresh = Store::open_in_memory().unwrap();
        assert_eq!(schema_objects(&s.conn), schema_objects(&fresh.conn));
        let e = s.ledger_entry(1).unwrap().unwrap();
        assert!(e.card_actions.is_empty());
        let e = sql_err(
            &s,
            r#"UPDATE ledger SET card_actions = '["카드 001: 완료 조건 1 체크"]' WHERE id = 1"#,
        );
        assert!(e.contains("작업 대장은 추가만 합니다"), "{e}");
        let mut row = ledger_row(1, "에이전트가 체크한 턴");
        row.card_actions = vec![
            "카드 001: 완료 조건 1 체크".into(),
            "카드 001: 진행 → 검토".into(),
        ];
        let id = s.add_ledger(&row).unwrap();
        assert_eq!(
            s.ledger_entry(id).unwrap().unwrap().card_actions,
            row.card_actions
        );
        assert!(
            s.conn
                .execute_batch(
                    "INSERT INTO ledger (requested_at, recorded_at, request, requester, node_id, wall_ms,
                         files, git_checked, outcome, is_error, result_text, card_actions)
                     VALUES ('x', 'x', 'x', 'x', 1, 0, '[]', 0, 'x', 0, '', '{}')"
                )
                .is_err()
        );
        drop(s);
    }

    #[test]
    fn 지역_시각을_utc로_바꾸고_때가_된_예약만_가져간다() {
        let (mut s, n) = ledger_store();
        let now = s.now().unwrap();
        let t = s.local_to_utc("00:00").unwrap();
        assert!(t > now, "{t} {now}");
        let full = s.local_to_utc("2030-01-02 03:04").unwrap();
        assert!(full.starts_with("2030-01-0"), "{full}");
        assert!(full.ends_with('Z'));
        assert_eq!(
            s.local_to_utc("2030-01-02T03:04").unwrap(),
            full,
            "T로 써도 같다"
        );
        let soon = s.local_to_utc("+2s").unwrap();
        assert!(soon > now, "{soon}");
        assert!(s.local_to_utc("+30m").unwrap() > soon);
        for bad in [
            "",
            "내일",
            "25:99",
            "2030-13-40 00:00",
            "+",
            "+0m",
            "+3y",
            "+-1m",
        ] {
            assert!(s.local_to_utc(bad).is_err(), "{bad}");
        }
        let new = |next_at: &str, every: Option<i64>| NewSchedule {
            node_id: n,
            card: Some(7),
            message: "정리".into(),
            next_at: next_at.into(),
            every_minutes: every,
            permission_mode: "dontAsk".into(),
            auth: "login".into(),
            model: Some("haiku".into()),
            max_budget_cents: Some(5),
            created_by: "김 직원".into(),
            max_runs: None,
            expires_at: None,
        };
        let once = s
            .add_schedule(&new("2000-01-01T00:00:00.000Z", None))
            .unwrap();
        let rep = s
            .add_schedule(&new("2000-01-01T00:00:00.000Z", Some(60)))
            .unwrap();
        let later = s
            .add_schedule(&new("2999-01-01T00:00:00.000Z", None))
            .unwrap();
        assert!(
            s.add_schedule(&new("2999-01-01T00:00:00.000Z", Some(5)))
                .is_err()
        );
        let due = s.take_due_schedules().unwrap();
        let ids: Vec<i64> = due.iter().map(|d| d.id).collect();
        assert_eq!(ids, [once.id, rep.id]);
        assert!(s.take_due_schedules().unwrap().is_empty());
        assert_eq!(s.schedule(once.id).unwrap().unwrap().next_at, None);
        let r = s.schedule(rep.id).unwrap().unwrap();
        let next = r.next_at.unwrap();
        assert!(next > now, "{next}");
        assert!(
            next.ends_with(":00:00.000Z"),
            "한 시간 간격을 지킨다: {next}"
        );
        s.schedule_ran(once.id, "completed", None).unwrap();
        let o = s.schedule(once.id).unwrap().unwrap();
        assert_eq!(o.last_outcome.as_deref(), Some("completed"));
        assert!(o.last_at.is_some());
        let all = s.schedules().unwrap();
        assert_eq!(all.len(), 3);
        assert_eq!(all.last().unwrap().id, once.id, "끝난 예약은 뒤");
        s.remove_schedule(later.id).unwrap();
        assert!(s.remove_schedule(later.id).is_err());
        let next = s
            .add_schedule(&new("2999-01-01T00:00:00.000Z", None))
            .unwrap();
        assert_eq!(next.id, later.id + 1);
        s.conn
            .execute("DELETE FROM setting WHERE key = ?1", [SCHEDULE_LAST])
            .unwrap();
        let waiting = s.add_ready(&start_wait(n, Some(next.id))).unwrap();
        s.remove_schedule(next.id).unwrap();
        s.conn
            .execute("DELETE FROM setting WHERE key = ?1", [SCHEDULE_LAST])
            .unwrap();
        let after = s
            .add_schedule(&new("2999-01-01T00:00:00.000Z", None))
            .unwrap();
        assert_eq!(after.id, next.id + 1);
        assert_eq!(waiting.schedule_id, Some(next.id));
    }

    fn start_wait(node_id: i64, schedule_id: Option<i64>) -> NewReadyRun {
        NewReadyRun {
            node_id,
            card: None,
            message: "점검".into(),
            options: Default::default(),
            auth: "login".into(),
            source: "schedule".into(),
            source_ref: "예약".into(),
            schedule_id,
        }
    }

    #[test]
    fn 뜨지_못한_시작을_찾는다() {
        let (s, n) = ledger_store();
        let r = s.add_ready(&start_wait(n, None)).unwrap();
        assert!(s.ready_never_ran().unwrap().is_empty());
        s.decide_ready(r.id, "started", "김").unwrap();
        let lost = s.ready_never_ran().unwrap();
        assert_eq!(lost.iter().map(|r| r.id).collect::<Vec<_>>(), [r.id]);
        s.begin_turn(n).unwrap();
        assert!(s.ready_never_ran().unwrap().is_empty());
    }

    #[test]
    fn 답을_적지_못한_마지막_턴은_끊긴_것으로_적는다() {
        let (s, n) = ledger_store();
        let end = |t: i64| {
            s.end_turn(
                t,
                &TurnRecord {
                    outcome: "completed".into(),
                    is_error: false,
                    cost_usd: None,
                    duration_ms: None,
                },
            )
            .unwrap()
        };
        let old = s.begin_turn(n).unwrap();
        end(old);
        let last = s.begin_turn(n).unwrap();
        end(last);
        assert_eq!(s.cut_unrecorded_turns("daemon_stopped").unwrap(), 1);
        let turns = s.turns(n).unwrap();
        assert_eq!(turns[0].outcome.as_deref(), Some("completed"));
        assert_eq!(turns[1].outcome.as_deref(), Some("daemon_stopped"));
        assert_eq!(s.cut_unrecorded_turns("daemon_stopped").unwrap(), 0);
    }

    #[test]
    fn 횟수와_만료에_닿은_예약은_꺼지고_까닭이_남는다() {
        let (mut s, n) = ledger_store();
        let new = |next_at: &str, max_runs: Option<i64>, expires_at: Option<&str>| NewSchedule {
            node_id: n,
            card: None,
            message: "점검".into(),
            next_at: next_at.into(),
            every_minutes: Some(60),
            permission_mode: "dontAsk".into(),
            auth: "api_key".into(),
            model: None,
            max_budget_cents: Some(5),
            created_by: "김 직원".into(),
            max_runs,
            expires_at: expires_at.map(str::to_string),
        };
        let past = "2000-01-01T00:00:00.000Z";
        assert!(s.add_schedule(&new(past, Some(0), None)).is_err());
        let two = s.add_schedule(&new(past, Some(2), None)).unwrap();
        assert_eq!((two.runs, two.max_runs, two.off_reason), (0, Some(2), None));
        assert_eq!(s.take_due_schedules().unwrap().len(), 1);
        let a = s.schedule(two.id).unwrap().unwrap();
        assert_eq!(a.runs, 1);
        assert!(a.next_at.is_some() && a.off_reason.is_none());
        s.schedule_ran(two.id, "completed", Some(1)).unwrap();
        assert_eq!(
            s.schedule(two.id).unwrap().unwrap().last_outcome.as_deref(),
            Some("completed")
        );
        s.conn
            .execute(
                "UPDATE schedule SET next_at = ?1 WHERE id = ?2",
                params![past, two.id],
            )
            .unwrap();
        assert_eq!(s.take_due_schedules().unwrap().len(), 1);
        let b = s.schedule(two.id).unwrap().unwrap();
        assert_eq!(b.runs, 2);
        assert_eq!(b.next_at, None, "꺼진 예약은 다음 실행이 없다");
        assert_eq!(b.off_reason.as_deref(), Some("횟수 상한 2번에 닿아 껐다"));
        s.schedule_ran(two.id, "completed", Some(2)).unwrap();
        let b = s.schedule(two.id).unwrap().unwrap();
        assert_eq!(
            b.last_outcome.as_deref(),
            Some("completed · 횟수 상한 2번에 닿아 껐다")
        );
        assert!(s.take_due_schedules().unwrap().is_empty());
        assert!(s.schedules().unwrap().iter().any(|x| x.id == two.id));

        let gone = s
            .add_schedule(&new(past, None, Some("2000-01-01T00:30:00.000Z")))
            .unwrap();
        assert!(
            s.take_due_schedules().unwrap().is_empty(),
            "만료는 돌지 않는다"
        );
        let g = s.schedule(gone.id).unwrap().unwrap();
        assert_eq!((g.runs, g.next_at.as_deref()), (0, None));
        let why = g.off_reason.clone().unwrap();
        assert!(
            why.starts_with("만료 시각 ") && why.ends_with("에 닿아 껐다"),
            "{why}"
        );
        assert_eq!(
            g.last_outcome.as_deref(),
            Some(format!("돌리지 않음: {why}").as_str())
        );
        assert!(g.last_at.is_some());

        let start: String = s
            .conn
            .query_row(
                "SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-30 minutes')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let soon = s.local_to_utc("+10m").unwrap();
        let last = s.add_schedule(&new(&start, None, Some(&soon))).unwrap();
        assert_eq!(s.take_due_schedules().unwrap().len(), 1);
        let l = s.schedule(last.id).unwrap().unwrap();
        assert_eq!((l.runs, l.next_at.as_deref()), (1, None));
        assert!(l.off_reason.as_deref().unwrap().starts_with("만료 시각 "));
        s.schedule_ran(last.id, "not_started", None).unwrap();
        let o = s.schedule(last.id).unwrap().unwrap().last_outcome.unwrap();
        assert!(o.starts_with("not_started · 만료 시각 "), "{o}");

        let free = s.add_schedule(&new(past, None, None)).unwrap();
        assert_eq!(s.take_due_schedules().unwrap().len(), 1);
        let f = s.schedule(free.id).unwrap().unwrap();
        assert!(f.next_at.is_some() && f.off_reason.is_none());
        assert_eq!(f.runs, 1);
    }

    #[test]
    fn 구판_db는_십판으로_올라가며_옛_예약은_상한이_없다() {
        let frozen: String = RELEASED_V9_SQL
            .lines()
            .filter(|l| !l.starts_with("--"))
            .map(|l| format!("{l}\n"))
            .collect();
        assert_eq!(
            frozen.trim_end(),
            schema_sql_through(9).trim_end(),
            "내보낸 9판까지의 스키마 상수가 바뀌었다(새 칸은 다음 판에 넣는다)"
        );
        let tmp = crate::scratch::Scratch::new("스키마 구판");
        let dir = tmp.to_path_buf();
        let path = dir.join(crate::paths::native(r"데이터 폴더\구판 노드.db"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let before = {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(&format!(
                "{RELEASED_V9_SQL} INSERT INTO node (kind, title, created_at) VALUES ('card', '카드', 'x');
                 INSERT INTO schedule (node_id, message, next_at, every_minutes, permission_mode, auth,
                     created_by, created_at, last_at, last_outcome)
                 VALUES (1, '옛 예약', '2000-01-01T00:00:00.000Z', 60, 'dontAsk', 'api_key', '김 직원', 'x',
                     'y', 'completed');"
            ))
            .unwrap();
            raw_insert(&c, "NULL", "구판 요청").unwrap();
            assert!(c.execute_batch("SELECT max_runs FROM schedule").is_err());
            ledger_rows_json(&c)
        };
        let mut s = Store::open(&path).unwrap();
        assert_eq!(ledger_rows_json(&s.conn), before);
        let fresh = Store::open_in_memory().unwrap();
        assert_eq!(schema_objects(&s.conn), schema_objects(&fresh.conn));
        let old = s.schedule(1).unwrap().unwrap();
        assert_eq!(old.message, "옛 예약");
        assert_eq!(old.last_outcome.as_deref(), Some("completed"));
        assert_eq!(
            (
                old.max_runs,
                old.expires_at.as_deref(),
                old.runs,
                old.off_reason.as_deref()
            ),
            (None, None, 0, None)
        );
        assert_eq!(s.take_due_schedules().unwrap().len(), 1);
        let o = s.schedule(1).unwrap().unwrap();
        assert!(o.next_at.is_some() && o.off_reason.is_none());
        assert_eq!(o.runs, 1);
        assert!(sql_err(&s, "UPDATE schedule SET max_runs = 0 WHERE id = 1").contains("CHECK"));
        assert!(sql_err(&s, "UPDATE schedule SET runs = -1 WHERE id = 1").contains("CHECK"));
        drop(s);
    }

    #[test]
    fn 십이판_db는_십삼판으로_올라가며_옛_대장_줄은_모델을_모른다() {
        let frozen: String = RELEASED_V12_SQL
            .lines()
            .filter(|l| !l.starts_with("--"))
            .map(|l| format!("{l}\n"))
            .collect();
        assert_eq!(
            frozen.trim(),
            schema_sql_through(12).trim(),
            "내보낸 12판까지의 스키마 상수가 바뀌었다(새 칸은 다음 판에 넣는다)"
        );
        let tmp = crate::scratch::Scratch::new("스키마 십이판");
        let path = tmp.join(crate::paths::native(r"데이터 폴더\십이판 노드.db"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let before = {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(&format!(
                "{RELEASED_V12_SQL} INSERT INTO node (kind, title, created_at) VALUES ('card', '카드', 'x');"
            ))
            .unwrap();
            raw_insert(&c, "NULL", "십이판 요청").unwrap();
            assert!(c.execute_batch("SELECT model FROM ledger").is_err());
            ledger_rows_json(&c)
        };
        let s = Store::open(&path).unwrap();
        assert!(s.migration_notes().is_empty());
        assert_eq!(ledger_rows_json(&s.conn), before);
        let fresh = Store::open_in_memory().unwrap();
        assert_eq!(schema_objects(&s.conn), schema_objects(&fresh.conn));
        let old = s.ledger_entry(1).unwrap().unwrap();
        assert_eq!(old.request, "십이판 요청");
        assert_eq!(old.run.model, None);
        assert_eq!(s.ledger_list(None, None).unwrap().0[0].model, None);
        let mut row = ledger_row(1, "새 요청");
        row.run.model = Some("claude-haiku-4-5".into());
        let id = s.add_ledger(&row).unwrap();
        assert_eq!(
            s.ledger_entry(id).unwrap().unwrap().run.model.as_deref(),
            Some("claude-haiku-4-5")
        );
        assert_eq!(
            s.ledger_list(None, None).unwrap().0[1].model.as_deref(),
            Some("claude-haiku-4-5")
        );
        sql_err(&s, "UPDATE ledger SET model = 'x' WHERE id = 1");
        drop(s);
    }

    #[test]
    fn 십사판_대장의_세션_누계는_턴_비용으로_어림하고_보고와_상한이_그것을_쓴다() {
        let tmp = crate::scratch::Scratch::new("스키마 십사판 비용");
        let path = tmp.join(crate::paths::native(r"데이터 폴더\십사판 비용.db"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let before = {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(&schema_sql_through(14)).unwrap();
            c.execute_batch(
                "INSERT INTO node (id, parent_id, kind, title, provider, native_session_id, fork_point, created_at)
                 VALUES (1, NULL, 'card', '가', 'claude', 'SA', NULL, 'x'),
                        (2, 1, 'card', '나', 'claude', 'SB', 'U1', 'x'),
                        (3, NULL, 'card', '다', 'codex', 'SC', NULL, 'x');",
            )
            .unwrap();
            for (id, node, sid, cost, cause, cref) in [
                (1, 1, "SA", "0.1117", "person", "NULL"),
                (2, 1, "SA", "0.1440", "schedule", "NULL"),
                (3, 1, "SA", "0.1785", "schedule", "NULL"),
                (4, 2, "SB", "0.2000", "handoff", "'넘기기 7'"),
                (5, 3, "SC", "NULL", "person", "NULL"),
                (6, 1, "NULL", "NULL", "person", "NULL"),
            ] {
                let sid = if sid == "NULL" {
                    sid.to_string()
                } else {
                    format!("'{sid}'")
                };
                c.execute_batch(&format!(
                    "INSERT INTO ledger (id, requested_at, recorded_at, request, requester, node_id, turn_id,
                         session_id, wall_ms, cost_usd, files, git_checked, outcome, is_error, result_text,
                         cause, cause_ref)
                     VALUES ({id}, {NOW}, {NOW}, '요청 {id}', '누군가', {node}, NULL, {sid}, 1, {cost},
                             '[]', 0, 'completed', 0, '', '{cause}', {cref})"
                ))
                .unwrap();
            }
            ledger_rows_json(&c)
        };
        let s = Store::open(&path).unwrap();
        assert_eq!(ledger_rows_json(&s.conn), before);
        let fresh = Store::open_in_memory().unwrap();
        assert_eq!(schema_objects(&s.conn), schema_objects(&fresh.conn));
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        let e = |id| s.ledger_entry(id).unwrap().unwrap();
        assert!(near(e(1).cost_usd.unwrap(), 0.1117) && !e(1).cost_guessed);
        for (id, turn, session) in [
            (2, 0.0323, 0.1440),
            (3, 0.0345, 0.1785),
            (4, 0.0215, 0.2000),
        ] {
            let x = e(id);
            assert!(near(x.cost_usd.unwrap(), turn), "{id}: {:?}", x.cost_usd);
            assert!(near(x.cost_session_usd.unwrap(), session), "{id}");
            assert!(x.cost_guessed, "{id}");
        }
        assert_eq!((e(5).cost_usd, e(5).cost_guessed), (None, false));
        let list = s.ledger_list(None, None).unwrap().0;
        assert!(near(list[1].cost_usd.unwrap(), 0.0323) && list[1].cost_guessed);

        let new = s
            .add_ledger(&NewLedgerEntry {
                session_id: Some("SA".into()),
                cost_usd: Some(0.05),
                cost_base_usd: Some(0.1785),
                cost_base_unread: false,
                run: LedgerRun {
                    cause: "schedule".into(),
                    ..Default::default()
                },
                requested_at: s.now().unwrap(),
                ..ledger_row(1, "새 요청")
            })
            .unwrap();
        let x = e(new);
        assert!(near(x.cost_usd.unwrap(), 0.05) && !x.cost_guessed);
        assert!(near(x.cost_session_usd.unwrap(), 0.2285));
        sql_err(
            &s,
            &format!("UPDATE ledger SET cost_base_usd = 0 WHERE id = {new}"),
        );

        let (c, unknown) = s.cost_of_nodes(&[1]).unwrap();
        assert!(near(c, 0.2285), "{c}");
        assert_eq!(unknown, 0);
        let (n, spent) = s.cause_last_day("schedule").unwrap();
        assert_eq!(n, 3);
        assert!(near(spent, 0.1168), "{spent}");
        let (_, _, used) = s.delegation_tree_used(99, "넘기기 7").unwrap();
        assert!(near(used, 0.0215), "{used}");
        let rows = s.ledger_between("2000-01-01", "2999-12-31").unwrap();
        let sum: f64 = rows.iter().filter_map(|r| r.cost_usd).sum();
        assert!(near(sum, 0.1117 + 0.0323 + 0.0215 + 0.0345 + 0.05), "{sum}");
        assert_eq!(rows.iter().filter(|r| r.cost_guessed).count(), 3);
        drop(s);
    }

    #[test]
    fn 음수_비용은_합을_깎지_못하고_읽지_못한_줄은_표시된다() {
        let (s, n) = ledger_store();
        let now = s.now().unwrap();
        let row = |cost: Option<f64>, base: Option<f64>, unread: bool| NewLedgerEntry {
            session_id: Some("S9".into()),
            cost_usd: cost,
            cost_base_usd: base,
            cost_base_unread: unread,
            requested_at: now.clone(),
            run: LedgerRun {
                cause: "trigger".into(),
                ..Default::default()
            },
            ..ledger_row(n, "요청")
        };
        let a = s.add_ledger(&row(Some(0.3), Some(0.0), false)).unwrap();
        let neg_new = s.add_ledger(&row(Some(-5.0), Some(0.0), false)).unwrap();
        let neg_old = s.add_ledger(&row(Some(-5.0), None, false)).unwrap();
        let after = s.add_ledger(&row(Some(0.1), None, false)).unwrap();
        let unread = s.add_ledger(&row(Some(0.4), Some(0.0), true)).unwrap();
        let e = |id| s.ledger_entry(id).unwrap().unwrap();
        assert_eq!(e(a).cost_usd, Some(0.3));
        assert_eq!(e(neg_new).cost_usd, Some(0.0));
        assert_eq!(e(neg_old).cost_usd, Some(0.0));
        assert!((e(after).cost_usd.unwrap() - 0.1).abs() < 1e-9);
        assert!(!e(a).cost_unread && e(unread).cost_unread);
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        let (c, _) = s.cost_of_nodes(&[n]).unwrap();
        assert!(near(c, 0.8), "{c}");
        let (_, spent) = s.cause_last_day("trigger").unwrap();
        assert!(near(spent, 0.8), "{spent}");
        let rows = s.ledger_between("2000-01-01", "2999-12-31").unwrap();
        assert!(rows.iter().all(|r| r.cost_usd.unwrap_or(0.0) >= 0.0));
        assert_eq!(rows.iter().filter(|r| r.cost_unread).count(), 1);
    }

    #[test]
    fn 십판_db는_십일판으로_올라가며_맡긴_일_표가_생긴다() {
        let frozen: String = RELEASED_V10_SQL
            .lines()
            .filter(|l| !l.starts_with("--"))
            .map(|l| format!("{l}\n"))
            .collect();
        assert_eq!(
            frozen.trim(),
            schema_sql_through(10).trim(),
            "내보낸 10판까지의 스키마 상수가 바뀌었다(새 칸은 다음 판에 넣는다)"
        );
        let tmp = crate::scratch::Scratch::new("스키마 십판");
        let path = tmp.join(crate::paths::native(r"데이터 폴더\십판 노드.db"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let before = {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(&format!(
                "{RELEASED_V10_SQL} INSERT INTO node (kind, title, created_at) VALUES ('card', '카드', 'x');"
            ))
            .unwrap();
            raw_insert(&c, "NULL", "십판 요청").unwrap();
            assert!(c.execute_batch("SELECT 1 FROM delegation").is_err());
            ledger_rows_json(&c)
        };
        let s = Store::open(&path).unwrap();
        assert!(s.migration_notes().is_empty());
        assert_eq!(ledger_rows_json(&s.conn), before);
        let fresh = Store::open_in_memory().unwrap();
        assert_eq!(schema_objects(&s.conn), schema_objects(&fresh.conn));
        assert!(s.delegation_list(50).unwrap().is_empty());
        let d = s
            .add_delegation(&NewDelegation {
                from_node: 1,
                to_node: 1,
                message: "옛 노드".into(),
                root: None,
                depth: 2,
            })
            .unwrap();
        s.end_delegation(d.id, Some(1), &[], None).unwrap();
        assert_eq!(s.delegations_for(1, true).unwrap().len(), 1);
        drop(s);
    }

    #[test]
    fn 앞_판이_적은_답의_주소도_읽을_때_뺀다() {
        let (s, node) = ledger_store();
        let old =
            "여는 파일입니다.\n```\nC:\\Users\\kim\\d\\worktrees\\앱\\060-열기\\index.html\n```";
        let id = s
            .add_ledger(&NewLedgerEntry {
                result_text: old.into(),
                ..ledger_row(node, "열기")
            })
            .unwrap();
        let got = s.ledger_entry(id).unwrap().unwrap().result_text;
        assert_eq!(got, crate::paths::without_claude_paths(old));
        assert!(got.contains("index.html") && !got.contains("kim"), "{got}");
        assert_eq!(crate::paths::without_claude_paths(&got), got);
    }

    #[test]
    fn 맡긴_일을_적고_끝난_모습을_가르고_닿은_것을_적는다() {
        let (s, from) = ledger_store();
        let to = s.add_node(&new(None, "card", "맡은 카드")).unwrap().id;
        let up = s.add_node(&new(None, "card", "위 카드")).unwrap().id;
        let give = |message: &str, root: Option<i64>| {
            s.add_delegation(&NewDelegation {
                from_node: from,
                to_node: to,
                message: message.into(),
                root,
                depth: if root.is_some() { 3 } else { 2 },
            })
            .unwrap()
        };
        let row = |outcome: &str, is_error: bool, text: &str| NewLedgerEntry {
            node_id: to,
            outcome: outcome.into(),
            is_error,
            result_text: text.into(),
            ..ledger_row(to, "맡김")
        };
        let long = format!("첫 줄\n둘째 줄\t{}", "가".repeat(300));
        let d1 = give(&long, None);
        assert_eq!(d1.state, "running");
        assert_eq!(d1.report_to, Some(from));
        assert_eq!(d1.root, d1.id);
        assert!(d1.task.starts_with("첫 줄 둘째 줄 가"), "{}", d1.task);
        assert_eq!(d1.task.chars().count(), DELEGATION_TASK);
        assert!(d1.ended_at.is_none() && d1.ledger_id.is_none() && d1.outcome.is_none());
        let d2 = give("막힐 일", Some(d1.id));
        assert_eq!(d2.root, d1.id);
        let d3 = give("멈출 일", Some(d1.id));
        let d4 = give("못 띄울 일", None);
        let d5 = give("사람에게 갈 일", None);
        assert!(
            s.add_delegation(&NewDelegation {
                from_node: 999,
                to_node: to,
                message: "x".into(),
                root: None,
                depth: 2,
            })
            .is_err()
        );

        let l1 = s.add_ledger(&row("completed", false, "다 했다")).unwrap();
        s.end_delegation(d1.id, Some(l1), &[], None).unwrap();
        let up_note = "[Dendra 덧붙임: 이 턴이 맡긴 일] 하는 중";
        let l2 = s
            .add_ledger(&row("completed", false, &format!("못 했다\n\n{up_note}")))
            .unwrap();
        s.end_delegation(
            d2.id,
            Some(l2),
            &["Bash".into(), "Write".into()],
            Some(up_note),
        )
        .unwrap();
        s.end_delegation(d2.id, Some(l1), &[], None).unwrap();
        let l4 = s
            .add_ledger(&row("not_started", true, "띄우지 못함"))
            .unwrap();
        s.end_delegation(d4.id, Some(l4), &[], None).unwrap();
        assert!(s.end_delegation(d5.id, Some(l4), &[], None).is_err());
        s.readdress_delegation(d5.id, None).unwrap();
        s.end_delegation(d5.id, None, &[], None).unwrap();
        assert_eq!(s.close_open_delegations().unwrap(), 1);
        let all = s.delegations_for(from, false).unwrap();
        let states: Vec<_> = all.iter().map(|d| d.state.as_str()).collect();
        assert_eq!(states, ["done", "blocked", "stopped", "error"]);
        assert_eq!(all[1].denied, ["Bash", "Write"]);
        assert_eq!(all[1].result_preview, "못 했다");
        assert_eq!(all[1].up_note.as_deref(), Some(up_note));
        assert_eq!(all[0].up_note, None);
        assert_eq!((all[0].depth, all[1].depth), (2, 3));
        assert_eq!(all[1].ledger_id, Some(l2));
        assert_eq!(all[2].outcome.as_deref(), Some("daemon_stopped"));
        assert_eq!(all[2].ledger_id, None);
        assert_eq!(s.delegation(d2.id).unwrap().unwrap(), all[1]);
        let d5 = s.delegation(d5.id).unwrap().unwrap();
        assert_eq!(d5.report_to, None);
        assert_eq!(d5.seen_how.as_deref(), Some("person"));

        assert_eq!(
            s.see_delegations(&[d3.id, d4.id], "wait").unwrap(),
            [d3.id, d4.id]
        );
        assert!(s.see_delegations(&[d3.id], "turn").unwrap().is_empty());
        assert_eq!(s.unsee_delegations(&[d4.id], "turn").unwrap(), 0);
        assert_eq!(s.unsee_delegations(&[d4.id], "wait").unwrap(), 1);
        let unseen: Vec<i64> = s
            .delegations_for(from, true)
            .unwrap()
            .iter()
            .map(|d| d.id)
            .collect();
        assert_eq!(unseen, [d1.id, d2.id, d4.id]);
        assert_eq!(
            s.see_delegations(&[d1.id, d2.id, d1.id], "up").unwrap(),
            [d1.id, d2.id]
        );
        let ids = |v: Vec<Delegation>| v.iter().map(|d| d.id).collect::<Vec<_>>();
        assert_eq!(ids(s.delegation_list(1).unwrap()), [d4.id, d5.id]);
        assert_eq!(ids(s.delegation_list(0).unwrap()), [d4.id]);

        let d6 = give("위로 갈 일", Some(d1.id));
        s.readdress_delegation(d6.id, Some(up)).unwrap();
        s.readdress_delegation(d1.id, Some(up)).unwrap();
        assert_eq!(s.delegation(d1.id).unwrap().unwrap().report_to, Some(from));
        assert_eq!(ids(s.delegations_for(up, true).unwrap()), [d6.id]);
        assert_eq!(s.cancel_delegations(&[to, up]).unwrap(), [d6.id]);
        assert!(s.delegations_for(up, true).unwrap().is_empty());

        assert!(s.set_delegation_continued(d2.id, "auto").unwrap());
        assert!(!s.set_delegation_continued(d2.id, "ready").unwrap());
        assert!(s.set_delegation_continued(d3.id, "ready").unwrap());
        let mut cont = row("completed", false, "이어 감");
        cont.cost_usd = Some(0.25);
        cont.run.cause = "handoff".into();
        cont.run.cause_ref = Some(format!("맡긴 일 줄기 {}: 이어 감", d1.id));
        s.add_ledger(&cont).unwrap();
        let (count, auto, spent) = s
            .delegation_tree_used(d1.id, &format!("맡긴 일 줄기 {}: ", d1.id))
            .unwrap();
        assert_eq!((count, auto), (4, 1));
        let base: f64 = [l1, l2]
            .iter()
            .map(|l| s.ledger_entry(*l).unwrap().unwrap().cost_usd.unwrap_or(0.0))
            .sum();
        assert!((spent - base - 0.25).abs() < 1e-9, "{spent}");
        assert_eq!(s.delegation_tree_used(d4.id, "없음: ").unwrap().0, 1);
        assert_eq!(s.delegation_tree_used(d4.id, "없음: ").unwrap().1, 0);
        assert_eq!(s.delegation_depth_of(d1.id, from).unwrap(), Some(1));
        assert_eq!(s.delegation_depth_of(d1.id, to).unwrap(), Some(3));
        assert_eq!(s.delegation_depth_of(d4.id, to).unwrap(), Some(2));
        assert_eq!(s.delegation_depth_of(d1.id, up).unwrap(), None);

        assert!(
            sql_err(
                &s,
                "UPDATE delegation SET seen_how = 'reply', seen_at = 'y'"
            )
            .contains("CHECK")
        );
        assert!(
            sql_err(
                &s,
                &format!("UPDATE delegation SET seen_how = NULL WHERE id = {}", d1.id)
            )
            .contains("CHECK")
        );
        assert!(
            sql_err(
                &s,
                &format!("UPDATE delegation SET ended_at = NULL WHERE id = {}", d1.id)
            )
            .contains("CHECK")
        );
    }

    #[test]
    fn 맡은_턴이_끝난_모습() {
        let no: [String; 0] = [];
        assert_eq!(delegation_state("completed", false, &no), "done");
        assert_eq!(
            delegation_state("completed", false, &["Bash".into()]),
            "blocked"
        );
        assert_eq!(delegation_state("aborted_streaming", true, &no), "stopped");
        assert_eq!(delegation_state("stopped", true, &no), "stopped");
        assert_eq!(delegation_state("not_started", true, &no), "error");
        assert_eq!(delegation_state("max_turns", true, &no), "error");
        assert_eq!(delegation_state("exited", true, &no), "error");
        assert_eq!(delegation_state("daemon_stopped", true, &no), "stopped");
    }

    #[test]
    fn 넘기기_기록과_비용() {
        let (s, n) = ledger_store();
        let h = Handoff {
            card: 2,
            from_card: 1,
            root_card: 1,
            depth: 1,
            node_id: Some(n),
            state: "started".into(),
            note: "x".into(),
            created_at: String::new(),
        };
        s.add_handoff(&h).unwrap();
        assert!(
            s.add_handoff(&Handoff {
                card: 3,
                ..h.clone()
            })
            .is_err()
        );
        assert_eq!(s.handoff(2).unwrap().unwrap().root_card, 1);
        assert_eq!(s.handoff_from(1).unwrap().unwrap().card, 2);
        assert!(s.handoff(1).unwrap().is_none());
        s.add_ledger(&ledger_row(n, "a")).unwrap();
        s.add_ledger(&ledger_row(n, "b")).unwrap();
        let turn = s.begin_turn(n).unwrap();
        s.add_ledger(&NewLedgerEntry {
            cost_usd: None,
            cost_base_usd: None,
            cost_base_unread: false,
            usage: None,
            turn_id: Some(turn),
            ..ledger_row(n, "c")
        })
        .unwrap();
        s.add_ledger(&NewLedgerEntry {
            cost_usd: None,
            cost_base_usd: None,
            cost_base_unread: false,
            usage: None,
            ..ledger_row(n, "d")
        })
        .unwrap();
        let (c, unknown) = s.cost_of_nodes(&[n]).unwrap();
        assert!((c - 0.008).abs() < 1e-9, "{c}");
        assert_eq!(unknown, 1);
        assert_eq!(s.cost_of_nodes(&[]).unwrap(), (0.0, 0));
    }

    #[test]
    fn 시작_기다림은_한_번만_정해진다() {
        let (s, n) = ledger_store();
        let new = NewReadyRun {
            node_id: n,
            card: Some(7),
            message: "어제 일을 정리한다".into(),
            options: crate::adapter::TurnOptions {
                permission_mode: Some("dontAsk".into()),
                max_budget_cents: Some(5),
                ..Default::default()
            },
            auth: "login".into(),
            source: "schedule".into(),
            source_ref: "예약 3".into(),
            schedule_id: Some(3),
        };
        let a = s.add_ready(&new).unwrap();
        let b = s.add_ready(&new).unwrap();
        assert_eq!(a.state, "waiting");
        assert_eq!(a.options, new.options);
        assert_eq!(s.ready_list(true).unwrap().len(), 2);
        let d = s.decide_ready(a.id, "started", "김 대리").unwrap();
        assert_eq!(
            (d.state.as_str(), d.decided_by.as_deref()),
            ("started", Some("김 대리"))
        );
        assert!(
            s.decide_ready(a.id, "started", "박 과장")
                .unwrap_err()
                .contains("이미 정해졌습니다")
        );
        assert!(
            s.decide_ready(99, "started", "x")
                .unwrap_err()
                .contains("없습니다")
        );
        s.decide_ready(b.id, "skipped", "x").unwrap();
        assert!(s.ready_list(true).unwrap().is_empty());
        assert_eq!(s.ready_list(false).unwrap().len(), 2);
        assert!(
            s.ready_list(false)
                .unwrap()
                .iter()
                .all(|r| r.last_error.is_none())
        );
        let c = s.add_ready(&new).unwrap();
        s.decide_ready(c.id, "started", "김 대리").unwrap();
        s.reopen_ready(c.id, "카드가 대기에 없다").unwrap();
        let c = s.ready(c.id).unwrap().unwrap();
        assert_eq!(c.state, "waiting");
        assert_eq!(c.decided_by, None);
        assert_eq!(c.last_error.as_deref(), Some("카드가 대기에 없다"));
        s.decide_ready(c.id, "skipped", "x").unwrap();
        s.ready_ran(a.id, Some(1)).unwrap();
        assert_eq!(s.ready(a.id).unwrap().unwrap().ledger_id, Some(1));
        assert!(s.decide_ready(b.id, "done", "x").is_err());
        assert!(
            s.add_ready(&NewReadyRun {
                auth: "api_key".into(),
                ..new.clone()
            })
            .is_err()
        );
        s.add_handoff(&Handoff {
            card: 2,
            from_card: 1,
            root_card: 1,
            depth: 1,
            node_id: Some(n),
            state: "ready".into(),
            note: String::new(),
            created_at: String::new(),
        })
        .unwrap();
        s.set_handoff_state(2, "started", None).unwrap();
        let h = s.handoff(2).unwrap().unwrap();
        assert_eq!((h.state.as_str(), h.node_id), ("started", Some(n)));
    }

    fn schema_objects(c: &Connection) -> Vec<(String, String, Option<String>)> {
        let mut st = c
            .prepare("SELECT type, name, sql FROM sqlite_master WHERE name NOT LIKE 'sqlite_%' ORDER BY type, name")
            .unwrap();
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn 대장_id는_양수만_되고_이상한_id를_넣으려_해도_계속_적힌다() {
        let (s, n) = ledger_store();
        assert_eq!(n, 1);
        let a = s.add_ledger(&ledger_row(n, "첫째")).unwrap();
        for id in ["-1", "0", "-9223372036854775808"] {
            let e = raw_insert(&s.conn, id, "음수").unwrap_err().to_string();
            assert!(e.contains("CHECK constraint"), "id {id}: {e}");
            s.add_ledger(&ledger_row(n, "그 뒤")).unwrap();
        }
        for id in [format!("{a}"), format!("'{a}'"), format!("{a}.0")] {
            for verb in ["INSERT OR REPLACE", "REPLACE"] {
                let sql = format!(
                    "{verb} INTO ledger (id, requested_at, recorded_at, request, requester,
                         node_id, wall_ms, files, git_checked, outcome, is_error, result_text)
                     VALUES ({id}, 'x', 'x', '바꿔치기', '누군가', 1, 0, '[]', 0, 'x', 0, '')"
                );
                let e = sql_err(&s, &sql);
                assert!(e.contains("작업 대장은 추가만 합니다"), "{sql}: {e}");
            }
        }
        assert_eq!(s.ledger_entry(a).unwrap().unwrap().request, "첫째");
        raw_insert(&s.conn, "NULL", "NULL id").unwrap();
        raw_insert(&s.conn, "9223372036854775807", "가장 큰 id").unwrap();
        for _ in 0..3 {
            let id = s.add_ledger(&ledger_row(n, "가장 큰 id 뒤")).unwrap();
            assert!(id > 0);
        }
        let (_, total) = s.ledger_list(None, None).unwrap();
        assert_eq!(total, 1 + 3 + 1 + 1 + 3);
        let bad: i64 = s
            .conn
            .query_row("SELECT count(*) FROM ledger WHERE id <= 0", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(bad, 0);
    }

    fn ledger_rows_json(c: &Connection) -> Vec<(i64, String)> {
        let mut stmt = c
            .prepare(
                "SELECT id, json_array(requested_at, recorded_at, request, requester, node_id,
                     turn_id, session_id, request_type, duration_ms, wall_ms, input_tokens,
                     output_tokens, cache_creation_tokens, cache_read_tokens, cost_usd, files,
                     git_checked, outcome, is_error, result_text)
                 FROM ledger ORDER BY id",
            )
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn 사판_db는_오판으로_올라가며_대장_줄과_트리거가_남는다() {
        let tmp = crate::scratch::Scratch::new("스키마 사판");
        let dir = tmp.to_path_buf();
        let path = dir.join("사판 대장.db");
        let before = {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(&format!(
                "{SCHEMA_V1} {SCHEMA_V2} {SCHEMA_V3} {SCHEMA_V4} PRAGMA user_version = 4;
                 INSERT INTO node (kind, title, created_at) VALUES ('card', '대장 카드', 'x');
                 INSERT INTO turn (node_id, started_at) VALUES (1, 'x');"
            ))
            .unwrap();
            c.execute_batch(
                "INSERT INTO ledger (requested_at, recorded_at, request, requester, node_id,
                     turn_id, session_id, duration_ms, wall_ms, input_tokens, output_tokens,
                     cache_creation_tokens, cache_read_tokens, cost_usd, files, git_checked,
                     outcome, is_error, result_text)
                 VALUES ('t1', 'r1', '첫 요청: 줄바꿈
과 \"따옴표\"', '사용자', 1, 1, 'S1', 2760, 3100, 4, 130, 19665, 5049, 0.004,
                     '[{\"path\":\"메모\\\\새 파일.txt\",\"tool\":true,\"git\":true}]', 1,
                     'completed', 0, '끝');
                 INSERT INTO ledger (requested_at, recorded_at, request, requester, node_id,
                     wall_ms, files, git_checked, outcome, is_error, result_text)
                 VALUES ('t2', 'r2', '둘째 요청', '사용자', 1, 5, '[]', 0, 'not_started', 1,
                     '띄우지 못함');
                 UPDATE ledger SET request_type = '문의' WHERE id = 1;",
            )
            .unwrap();
            raw_insert(&c, "-1", "막는 줄").unwrap();
            let e = c
                .execute_batch(
                    "INSERT INTO ledger (requested_at, recorded_at, request, requester, node_id,
                         wall_ms, files, git_checked, outcome, is_error, result_text)
                     VALUES ('t', 'r', '막힌 요청', '사용자', 1, 0, '[]', 0, 'x', 0, '')",
                )
                .unwrap_err()
                .to_string();
            assert!(
                e.contains("덮어쓸 수 없습니다"),
                "4판의 고장이 재현되지 않음: {e}"
            );
            ledger_rows_json(&c)
        };
        assert_eq!(
            before.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
            [-1, 1, 2]
        );

        let s = Store::open(&path).unwrap();
        let v: i64 = s
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, SCHEMA_VERSION);
        let after = ledger_rows_json(&s.conn);
        assert_eq!(
            after,
            vec![
                before[1].clone(),
                before[2].clone(),
                (3, before[0].1.clone())
            ]
        );
        let e1 = s.ledger_entry(1).unwrap().unwrap();
        assert_eq!(e1.request_type.as_deref(), Some("문의"));
        assert_eq!(e1.files[0].path, r"메모\새 파일.txt");
        assert_eq!(e1.usage.unwrap().total(), 4 + 130 + 19665 + 5049);
        let id = s.add_ledger(&ledger_row(1, "올린 뒤 요청")).unwrap();
        assert_eq!(id, 4);
        let schema = |name: &str| -> Option<String> {
            s.conn
                .query_row(
                    "SELECT sql FROM sqlite_master WHERE name = ?1",
                    [name],
                    |r| r.get(0),
                )
                .optional()
                .unwrap()
        };
        assert!(schema("ledger").unwrap().contains("CHECK (id > 0)"));
        assert!(schema("ledger_node").is_some());
        assert!(schema("ledger_v4").is_none());
        assert!(schema("ledger_no_replace").unwrap().contains("NEW.id > 0"));
        assert!(schema("ledger_no_delete").is_some());
        assert!(schema("ledger_no_update").is_some());
        for sql in [
            "DELETE FROM ledger WHERE id = 1",
            "UPDATE ledger SET request = '바꿈' WHERE id = 2",
            "UPDATE ledger SET request_type = '버그' WHERE id = 1",
        ] {
            let e = sql_err(&s, sql);
            assert!(e.contains("작업 대장은 추가만 합니다"), "{sql}: {e}");
        }
        raw_insert(&s.conn, "-1", "다시").unwrap_err();
        s.set_ledger_type(2, "버그").unwrap();
        drop(s);

        let s = Store::open(&path).unwrap();
        assert_eq!(s.ledger_list(None, None).unwrap().1, 4);
        assert_eq!(
            s.ledger_entry(2).unwrap().unwrap().request_type.as_deref(),
            Some("버그")
        );
        drop(s);
    }

    fn v4_db(name: &str) -> (crate::scratch::Scratch, std::path::PathBuf) {
        let dir = crate::scratch::Scratch::new(name);
        let path = dir.join("사판 대장.db");
        let c = Connection::open(&path).unwrap();
        c.execute_batch(&format!(
            "{} INSERT INTO node (kind, title, created_at) VALUES ('card', '대장 카드', 'x');
             INSERT INTO turn (node_id, started_at) VALUES (1, 'x');",
            schema_sql_through(4)
        ))
        .unwrap();
        (dir, path)
    }

    #[test]
    fn 외래_키가_깨진_사판_db도_오판으로_올라가며_줄을_모두_지킨다() {
        let (_dir, path) = v4_db("외래 키 깨진 사판");
        let before = {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(
                "PRAGMA foreign_keys = OFF;
                 INSERT INTO ledger (requested_at, recorded_at, request, requester, node_id,
                     turn_id, wall_ms, files, git_checked, outcome, is_error, result_text)
                 VALUES ('t1', 'r1', '고아 줄', '사용자', 999, 777, 5, '[]', 0, 'completed', 0, '');
                 INSERT INTO ledger (requested_at, recorded_at, request, requester, node_id,
                     turn_id, wall_ms, files, git_checked, outcome, is_error, result_text)
                 VALUES ('t2', 'r2', '보통 줄', '사용자', 1, 1, 5, '[]', 0, 'completed', 0, '');",
            )
            .unwrap();
            raw_insert(&c, "-1", "막는 줄").unwrap();
            ledger_rows_json(&c)
        };
        assert_eq!(
            before.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
            [-1, 1, 2]
        );

        let s = Store::open(&path).unwrap();
        let v: i64 = s
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, SCHEMA_VERSION);
        let fk: i64 = s
            .conn
            .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
            .unwrap();
        assert_eq!(fk, 1, "판 올리기 뒤 외래 키가 꺼져 있다");
        assert_eq!(
            ledger_rows_json(&s.conn),
            vec![
                before[1].clone(),
                before[2].clone(),
                (3, before[0].1.clone())
            ]
        );
        assert_eq!(
            s.migration_notes(),
            [
                "ledger 줄 1개가 node에 없는 줄을 가리킨다(rowid 1). 줄은 그대로 두었다.",
                "ledger 줄 1개가 turn에 없는 줄을 가리킨다(rowid 1). 줄은 그대로 두었다.",
            ]
        );
        let e = s.add_ledger(&ledger_row(999, "없는 노드")).unwrap_err();
        assert!(e.contains("FOREIGN KEY"), "{e}");
        assert_eq!(s.add_ledger(&ledger_row(1, "올린 뒤")).unwrap(), 4);
        s.set_ledger_type(1, "문의").unwrap();
        drop(s);

        let s = Store::open(&path).unwrap();
        assert!(s.migration_notes().is_empty());
        assert_eq!(s.ledger_list(None, None).unwrap().1, 4);
        drop(s);
    }

    #[test]
    fn 판_올리기가_실패해도_외래_키는_켜지고_db는_그대로다() {
        let (_dir, path) = v4_db("판 올리기 실패");
        {
            let c = Connection::open(&path).unwrap();
            raw_insert(&c, "-1", "막는 줄").unwrap();
            c.execute_batch("CREATE TABLE ledger_v4 (x);").unwrap();
        }
        let mut c = Connection::open(&path).unwrap();
        c.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        let e = prepare_schema(&mut c).unwrap_err().to_string();
        assert!(e.contains("ledger_v4"), "{e}");
        let fk: i64 = c
            .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
            .unwrap();
        assert_eq!(fk, 1);
        assert!(c.is_autocommit(), "트랜잭션이 남았다");
        let v: i64 = c
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, 4);
        assert_eq!(ledger_rows_json(&c).len(), 1);
        drop(c);
        let e = Store::open(&path).err().unwrap();
        assert!(e.contains("DB를 준비할 수 없습니다"), "{e}");
    }

    #[test]
    fn 오판_db는_육판으로_올라가며_설정_표가_생기고_자료가_남는다() {
        let tmp = crate::scratch::Scratch::new("스키마 오판");
        let dir = tmp.to_path_buf();
        let path = dir.join(crate::paths::native(r"데이터 폴더\오판 노드.db"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let before = {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(&format!(
                "{} INSERT INTO node (kind, title, provider, native_session_id, cwd, created_at)
                     VALUES ('card', '오판 카드', 'claude', 'S1', 'C:\\작업 폴더', 'x');
                 INSERT INTO turn (node_id, started_at, outcome) VALUES (1, 'x', 'completed');
                 INSERT INTO assistant_message (uuid, turn_id, preview) VALUES ('U1', 1, '사과');",
                schema_sql_through(5)
            ))
            .unwrap();
            raw_insert(&c, "NULL", "오판 요청").unwrap();
            c.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
            c.execute_batch(
                "INSERT INTO ledger (requested_at, recorded_at, request, requester, node_id,
                     wall_ms, files, git_checked, outcome, is_error, result_text)
                 VALUES ('t', 'r', '고아 줄', '사용자', 999, 0, '[]', 0, 'x', 0, '')",
            )
            .unwrap();
            assert!(c.execute_batch("SELECT 1 FROM setting").is_err());
            ledger_rows_json(&c)
        };

        let s = Store::open(&path).unwrap();
        let v: i64 = s
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, SCHEMA_VERSION);
        let fk: i64 = s
            .conn
            .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
            .unwrap();
        assert_eq!(fk, 1);
        assert_eq!(
            s.migration_notes(),
            ["ledger 줄 1개가 node에 없는 줄을 가리킨다(rowid 2). 줄은 그대로 두었다."]
        );
        assert_eq!(ledger_rows_json(&s.conn), before);
        assert_eq!(s.get_node(1).unwrap().unwrap().title, "오판 카드");
        assert_eq!(s.last_assistant_uuid(1).unwrap().as_deref(), Some("U1"));
        let triggers: i64 = s
            .conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'trigger' AND tbl_name = 'ledger'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(triggers, 3);
        sql_err(&s, "DELETE FROM ledger");

        assert_eq!(s.setting(SETTING_KNOWLEDGE_REPO).unwrap(), None);
        let repo = r"C:\Users\사용자\회사 지식\지식 저장소";
        s.set_setting(SETTING_KNOWLEDGE_REPO, repo).unwrap();
        assert_eq!(
            s.setting(SETTING_KNOWLEDGE_REPO).unwrap().as_deref(),
            Some(repo)
        );
        s.set_setting(SETTING_KNOWLEDGE_REPO, "D:\\다른 곳")
            .unwrap();
        s.set_setting(SETTING_KNOWLEDGE_REPO, repo).unwrap();
        assert!(s.set_setting("", "x").is_err());
        assert_eq!(s.today().unwrap().len(), 10);
        drop(s);

        let s = Store::open(&path).unwrap();
        assert!(s.migration_notes().is_empty());
        assert_eq!(
            s.setting(SETTING_KNOWLEDGE_REPO).unwrap().as_deref(),
            Some(repo)
        );
        let n: i64 = s
            .conn
            .query_row("SELECT count(*) FROM setting", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
        assert_eq!(s.ledger_list(None, None).unwrap().1, 2);
        drop(s);
    }

    #[test]
    fn 육판_db는_칠판으로_올라가며_서비스와_worktree_표가_생기고_자료가_남는다() {
        let tmp = crate::scratch::Scratch::new("스키마 육판");
        let dir = tmp.to_path_buf();
        let path = dir.join(crate::paths::native(r"데이터 폴더\육판 노드.db"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let knowledge = r"C:\Users\사용자\회사 지식\지식 저장소";
        let before = {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(&format!(
                "{} INSERT INTO node (kind, title, provider, native_session_id, cwd, created_at)
                     VALUES ('card', '카드 001 육판 카드', 'claude', 'S1', '{knowledge}', 'x');
                 INSERT INTO turn (node_id, started_at, outcome) VALUES (1, 'x', 'completed');
                 INSERT INTO setting (key, value, updated_at) VALUES ('knowledge_repo', '{knowledge}', 'x');",
                schema_sql_through(6)
            ))
            .unwrap();
            raw_insert(&c, "NULL", "육판 요청").unwrap();
            assert!(c.execute_batch("SELECT 1 FROM service").is_err());
            assert!(c.execute_batch("SELECT 1 FROM worktree").is_err());
            ledger_rows_json(&c)
        };

        let s = Store::open(&path).unwrap();
        let v: i64 = s
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, SCHEMA_VERSION);
        assert!(s.migration_notes().is_empty());
        let fk: i64 = s
            .conn
            .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
            .unwrap();
        assert_eq!(fk, 1);
        assert_eq!(ledger_rows_json(&s.conn), before);
        let node = s.get_node(1).unwrap().unwrap();
        assert_eq!(node.title, "카드 001 육판 카드");
        assert_eq!(node.cwd.as_deref(), Some(knowledge));
        assert_eq!(node.worktree, None);
        assert_eq!(
            s.setting(SETTING_KNOWLEDGE_REPO).unwrap().as_deref(),
            Some(knowledge)
        );
        sql_err(&s, "DELETE FROM ledger");

        let repo = r"D:\코드 저장소\결제 서비스";
        assert_eq!(s.service("결제").unwrap(), None);
        let (svc, old) = s.set_service("결제", repo).unwrap();
        assert_eq!(
            (svc.name.as_str(), svc.repo.as_str(), old),
            ("결제", repo, None)
        );
        let moved = r"E:\옮긴 곳\결제 서비스";
        let (svc, old) = s.set_service("결제", moved).unwrap();
        assert_eq!(svc.repo, moved);
        assert_eq!(old.as_deref(), Some(repo));
        s.set_service("가 서비스", repo).unwrap();
        let names: Vec<String> = s.services().unwrap().into_iter().map(|x| x.name).collect();
        assert_eq!(names, ["가 서비스", "결제"]);
        assert!(s.set_service("", repo).is_err());

        let wt = WorktreeRecord {
            node_id: 1,
            service: "결제".into(),
            path: r"C:\데이터 폴더\worktrees\결제\001-육판-카드".into(),
            branch: "dendra/001".into(),
            base: "refs/heads/main".into(),
            created_at: String::new(),
            git_id: Some("001-육판-카드".into()),
        };
        let n = s.put_worktree(&wt).unwrap();
        assert_eq!(n.worktree.as_deref(), Some(wt.path.as_str()));
        assert_eq!(n.cwd.as_deref(), Some(knowledge), "cwd와 섞지 않는다");
        let got = s.worktree(1).unwrap().unwrap();
        assert_eq!(
            (got.branch.as_str(), got.base.as_str()),
            ("dendra/001", "refs/heads/main")
        );
        assert_eq!(s.worktrees_of("결제").unwrap().len(), 1);
        assert!(s.worktrees_of("가 서비스").unwrap().is_empty());
        assert!(
            s.put_worktree(&WorktreeRecord {
                node_id: 99,
                ..wt.clone()
            })
            .is_err()
        );
        drop(s);

        let s = Store::open(&path).unwrap();
        assert_eq!(s.service("결제").unwrap().unwrap().repo, moved);
        assert_eq!(s.worktree(1).unwrap().unwrap().path, wt.path);
        assert_eq!(s.worktree(1).unwrap().unwrap().git_id, wt.git_id);
        s.remove_worktree(1).unwrap();
        assert_eq!(s.worktree(1).unwrap(), None);
        assert_eq!(s.get_node(1).unwrap().unwrap().worktree, None);
        drop(s);
    }

    #[test]
    fn 한글과_공백이_있는_경로의_파일_db는_다시_열어도_남는다() {
        let tmp = crate::scratch::Scratch::new("저장소");
        let dir = tmp.to_path_buf();
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("노드 목록.db");
        let first = {
            let s = Store::open(&path).unwrap();
            s.add_node(&new(None, "company", "다시 열기 시험")).unwrap()
        };
        let s = Store::open(&path).unwrap();
        assert_eq!(s.list_nodes().unwrap(), vec![first]);
        drop(s);
    }

    #[test]
    fn 시작_기다림_근거의_머리를_화면_말로_보인다() {
        crate::lang::with(crate::lang::Lang::En, || {
            assert_eq!(
                ready_source_label("맡긴 일 결과 이어가기: result of delegated job 3 (node 5)."),
                "Continue with delegated results: result of delegated job 3 (node 5)."
            );
            assert_eq!(
                ready_source_label("큐레이터 하루 정리"),
                "Dusty's daily tidy-up"
            );
            assert_eq!(ready_source_label("Schedule 3"), "Schedule 3");
        });
        crate::lang::with(crate::lang::Lang::Ko, || {
            assert_eq!(
                ready_source_label("맡기기 승인 기다림: 노드 2"),
                "맡기기 승인 기다림: 노드 2"
            );
        });
    }

    #[test]
    fn 옮겨_오는_카드의_번호를_한꺼번에_바꾼다() {
        let s = Store::open_in_memory().unwrap();
        let h = |card: u32, from: u32, root: u32| Handoff {
            card,
            from_card: from,
            root_card: root,
            depth: 1,
            node_id: None,
            state: "ready".into(),
            note: String::new(),
            created_at: "2026-12-20T00:00:00Z".into(),
        };
        s.add_handoff(&h(2, 1, 1)).unwrap();
        s.add_handoff(&h(3, 2, 1)).unwrap();
        let pre = "card_proposal\u{1f}C:\\회사\\지식\u{1f}";
        s.set_setting(&format!("{pre}1"), "제안 1").unwrap();
        s.set_setting(&format!("{pre}2"), "제안 2").unwrap();
        s.set_setting(&format!("{pre}9"), "제안 9").unwrap();
        s.set_setting("card_proposal\u{1f}다른 저장소\u{1f}4", "남의 것")
            .unwrap();
        assert_eq!(
            s.card_numbers_in_use(pre)
                .unwrap()
                .into_iter()
                .collect::<Vec<_>>(),
            [1, 2, 3, 9]
        );
        s.renumber_cards(&[(1, 2), (2, 3), (3, 4)], pre).unwrap();
        assert_eq!(s.handoff(3).unwrap().unwrap().from_card, 2);
        assert_eq!(s.handoff(3).unwrap().unwrap().root_card, 2);
        assert_eq!(s.handoff(4).unwrap().unwrap().from_card, 3);
        assert!(s.handoff(2).unwrap().is_none());
        assert_eq!(
            s.setting(&format!("{pre}2")).unwrap().as_deref(),
            Some("제안 1")
        );
        assert_eq!(
            s.setting(&format!("{pre}3")).unwrap().as_deref(),
            Some("제안 2")
        );
        assert_eq!(s.setting(&format!("{pre}1")).unwrap(), None);
        assert_eq!(
            s.setting(&format!("{pre}9")).unwrap().as_deref(),
            Some("제안 9")
        );
        assert!(s.renumber_cards(&[(2, 8), (3, 9)], pre).is_err());
        assert_eq!(
            s.setting(&format!("{pre}2")).unwrap().as_deref(),
            Some("제안 1")
        );
        assert!(s.handoff(3).unwrap().is_some());
        assert!(s.renumber_cards(&[(2, 8), (3, 8)], pre).is_err());
        assert_eq!(
            s.setting("card_proposal\u{1f}다른 저장소\u{1f}4")
                .unwrap()
                .as_deref(),
            Some("남의 것")
        );
    }

    #[test]
    fn 오래된_작업판_바꾸기_줄을_지운다() {
        let s = Store::open_in_memory().unwrap();
        let add = |repo: &str, state: &str| {
            s.add_board_op(&NewBoardOp {
                repo,
                card: 1,
                kind: "note",
                body: "{}",
                who: "김",
                node: None,
                today: "2026-12-20",
                state,
            })
            .unwrap()
        };
        let old_pushed = add("가 저장소", "pending");
        let old_dropped = add("가 저장소", "pending");
        let old_after = add("가 저장소", "pending");
        let fresh = add("가 저장소", "pending");
        let waiting = add("가 저장소", "turn_wait");
        let open = add("가 저장소", "pending");
        let other = add("나 저장소", "pending");
        for id in [old_pushed, old_after, fresh, other] {
            s.set_board_op_state(id, "pushed", None).unwrap();
        }
        s.set_board_op_state(old_dropped, "dropped", Some("까닭"))
            .unwrap();
        s.set_board_op_after_done(old_after, true).unwrap();
        for id in [old_pushed, old_dropped, old_after, other] {
            s.conn
                .execute(
                    "UPDATE board_op SET done_at = '2026-10-01T00:00:00.000Z' WHERE id = ?1",
                    [id],
                )
                .unwrap();
        }
        let ids = |repo: &str, states: &[&str]| -> Vec<i64> {
            s.board_ops(repo, states)
                .unwrap()
                .iter()
                .map(|o| o.id)
                .collect()
        };
        assert_eq!(ids("가 저장소", &["pending", "turn_wait"]), [waiting, open]);
        assert_eq!(ids("가 저장소", &["dropped"]), [old_dropped]);
        assert!(ids("가 저장소", &[]).is_empty());
        assert_eq!(s.board_op_repos().unwrap(), ["가 저장소", "나 저장소"]);
        assert_eq!(s.prune_board_ops(30).unwrap(), 3);
        assert_eq!(
            ids("가 저장소", &["pending", "turn_wait", "pushed", "dropped"]),
            [old_after, fresh, waiting, open]
        );
        assert!(ids("나 저장소", &["pushed"]).is_empty());
        let plan: String = s
            .conn
            .query_row(
                "EXPLAIN QUERY PLAN SELECT id FROM board_op WHERE repo = ?1 AND state IN (?2, ?3)",
                ["가 저장소", "pending", "turn_wait"],
                |r| r.get(3),
            )
            .unwrap();
        assert!(plan.contains("board_op_open"), "{plan}");
    }
}
