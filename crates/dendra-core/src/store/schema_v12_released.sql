-- Frozen copy of the schema SQL for ledger versions 1 to 12, as released.
-- Do not edit. Upgrade tests build a version 12 database from this copy, not from the current code.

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

ALTER TABLE node ADD COLUMN cwd TEXT;
UPDATE node SET cwd = worktree, worktree = NULL
    WHERE native_session_id IS NOT NULL AND worktree IS NOT NULL;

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

CREATE TABLE setting (
    key        TEXT PRIMARY KEY CHECK (length(key) > 0),
    value      TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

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

ALTER TABLE schedule ADD COLUMN max_runs INTEGER CHECK (max_runs IS NULL OR max_runs >= 1);
ALTER TABLE schedule ADD COLUMN expires_at TEXT;
ALTER TABLE schedule ADD COLUMN runs INTEGER NOT NULL DEFAULT 0 CHECK (runs >= 0);
ALTER TABLE schedule ADD COLUMN off_reason TEXT;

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

ALTER TABLE worktree ADD COLUMN git_id TEXT;
PRAGMA user_version = 12;
