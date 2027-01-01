use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use dendra_core::adapter::{
    Adapter, AuthKind, AuthUse, AuthWant, Control, Event, FileEdit, Open, OpenRequest, Part,
    PermissionAnswer, PermissionAsk, SessionProfile, TurnEnd, TurnOptions, env_present,
    new_session_id,
};
use dendra_core::lang::{self, Lang};
use dendra_core::paths;
use dendra_core::proto::{SessionInfo, TurnReport};
use dendra_core::store::{LedgerRun, NewLedgerEntry, Node, Store, TurnRecord};
use dendra_core::{t, t_in};

use crate::touched::{self, GitSnapshot};
use crate::transcript::{Backup, Ensured, Saved};
use crate::words;

mod fold;
pub(crate) use fold::FoldMode;

const EXIT_GRACE: Duration = Duration::from_secs(5);

const CLIENT_POLL: Duration = Duration::from_millis(200);

const LEFT_DENIED: &str = dendra_core::ko!(
    "화면이 닫혀 답할 사람이 없어 거절했습니다. 이 동작은 하지 않았습니다. 허락 없이 할 수 있는 만큼 \
     하고, 답의 맨 앞에 허락이 없어 하지 못한 일을 분명히 적으십시오. 사람이 다시 시키면 이어서 할 수 있다고 말하십시오. \
     막힌 동작을 다른 길로 돌아 하지 않습니다."
);

const INTERRUPT_GRACE: Duration = Duration::from_secs(10);

const SPAWN_WAIT: Duration = Duration::from_secs(30);

const PREVIEW_CHARS: usize = 200;

pub const PERMISSION_WAIT: Duration = Duration::from_secs(1800);

pub const PERMISSION_LOG: &str = "permissions.jsonl";

pub struct Sessions {
    closing: AtomicBool,
    pub store: Mutex<Store>,
    pub(crate) adapter: Box<dyn Adapter>,
    pub(crate) both: Option<crate::agents::Both>,
    runs: Arc<Mutex<HashMap<i64, Run>>>,
    ended: Arc<Changed>,
    backup: Backup,
    worktrees: Option<std::path::PathBuf>,
    data: Option<std::path::PathBuf>,
    user_home: Option<dendra_core::personal::scan::Home>,
    dndr: Option<std::path::PathBuf>,
    dndr_source: Option<std::path::PathBuf>,
    personal_seal: Mutex<Option<String>>,
    notices: Vec<String>,
    late_notices: Mutex<Vec<String>>,
    pub(crate) queue: Mutex<Option<crate::unattended::Queue>>,
    pub(crate) triggers_pending: std::sync::atomic::AtomicU32,
    pub(crate) schedules_pending: std::sync::atomic::AtomicU32,
    pub(crate) triggers_cents: std::sync::atomic::AtomicU64,
    pub(crate) schedules_cents: std::sync::atomic::AtomicU64,
    pub(crate) caps: Mutex<()>,
    onboarding: Option<std::sync::Arc<dyn crate::web::Onboarding>>,
    pub(crate) ready_lock: Mutex<()>,
    asks: Arc<Mutex<HashMap<String, Pending>>>,
    ask_wait: Duration,
    fold: FoldMode,
    fold_rest: i64,
    ask_threads: Arc<std::sync::atomic::AtomicUsize>,
    pub(crate) limits: crate::limits::Limits,
    revoke_backoff: Mutex<RevokeBackoff>,
    pub(crate) done_said: Mutex<HashMap<(u32, usize), Option<String>>>,
    pub(crate) done_given: Mutex<HashMap<i64, Vec<u32>>>,
    pub(crate) rules_left: Mutex<HashMap<i64, Vec<String>>>,
}

#[derive(Default)]
pub(crate) struct Changed {
    cv: Condvar,
    generation: AtomicU64,
}

impl Changed {
    fn bump(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.cv.notify_all();
    }
}

#[derive(Default)]
pub(crate) struct RevokeBackoff {
    wait: HashMap<std::path::PathBuf, (u32, Instant)>,
}

const REVOKE_BACKOFF_FIRST: Duration = Duration::from_secs(60);
const REVOKE_BACKOFF_MAX: Duration = Duration::from_secs(32 * 60);

impl RevokeBackoff {
    pub(crate) fn waiting(&self, repo: &Path, now: Instant) -> bool {
        self.wait.get(repo).is_some_and(|(_, at)| now < *at)
    }

    pub(crate) fn after(&mut self, repo: &Path, r: &dendra_core::isolate::Revoke, now: Instant) {
        if !matches!(r, dendra_core::isolate::Revoke::Problem(_)) {
            self.wait.remove(repo);
            return;
        }
        let n = self.wait.get(repo).map_or(0, |(n, _)| *n).saturating_add(1);
        let gap = REVOKE_BACKOFF_FIRST
            .saturating_mul(1u32 << (n - 1).min(16))
            .min(REVOKE_BACKOFF_MAX);
        self.wait.insert(repo.to_path_buf(), (n, now + gap));
    }
}

struct Pending {
    node_id: i64,
    control: Arc<dyn Control>,
    input: serde_json::Value,
    tool: String,
    asked: words::Asked,
    offer: Option<(String, String, String)>,
    rest: bool,
    scripts: Vec<crate::script_peek::Seen>,
    _wake: std::sync::mpsc::Sender<()>,
}

struct Plan {
    folded: Option<String>,
    provider: String,
    open: Open,
    cwd: String,
    needs: Option<(String, String)>,
}

struct Later<T> {
    job: Mutex<Option<std::thread::JoinHandle<T>>>,
    done: std::sync::OnceLock<T>,
}

impl<T: Default + Send + 'static> Later<T> {
    fn start(f: impl FnOnce() -> T + Send + 'static) -> Self {
        Later {
            job: Mutex::new(Some(std::thread::spawn(f))),
            done: std::sync::OnceLock::new(),
        }
    }

    fn get(&self) -> &T {
        self.done.get_or_init(|| {
            let job = self.job.lock().unwrap_or_else(|e| e.into_inner()).take();
            job.and_then(|j| j.join().ok()).unwrap_or_default()
        })
    }
}

#[derive(Clone, Copy)]
struct Ask<'a> {
    message: &'a str,
    options: &'a TurnOptions,
    on: &'a dyn Fn(Progress),
    asks: bool,
    before: &'a Later<Option<GitSnapshot>>,
    auth: AuthWant,
    unattended: bool,
    starts_cards: bool,
    said: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunBy {
    /// `person`, `schedule`, `handoff`, `trigger`(`dendra_core::store::CAUSES`).
    pub cause: &'static str,
    pub cause_ref: Option<String>,
    pub auth: AuthWant,
    pub requester: Option<String>,
    pub via: Vec<i64>,
    pub slot: Option<u64>,
    pub tree: Option<Tree>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tree {
    pub delegation: Option<i64>,
    pub root: i64,
    pub depth: u32,
    pub budget: Option<u64>,
}

impl RunBy {
    pub fn person() -> RunBy {
        RunBy {
            cause: "person",
            cause_ref: None,
            auth: AuthWant::Inherit,
            requester: None,
            via: Vec::new(),
            slot: None,
            tree: None,
        }
    }

    pub fn person_written(&self) -> bool {
        self.cause == "person" && self.cause_ref.is_none() && self.via.is_empty()
    }
}

fn data_only_profile(p: SessionProfile) -> SessionProfile {
    let mut disallowed_tools = p.disallowed_tools;
    disallowed_tools.push("mcp__*".into());
    SessionProfile {
        append_prompt_file: None,
        turn_note: None,
        mcp_config_file: None,
        plugin_dirs: Vec::new(),
        disallowed_tools,
        tools: Some(Vec::new()),
        no_project: true,
        off_card: true,
        codex: None,
        ..p
    }
}

fn unsupported(node_id: i64, provider: &str) -> String {
    t!(
        "노드 {node_id}의 에이전트({provider})는 아직 지원하지 않습니다.",
        node_id = node_id,
        provider = provider
    )
}

pub fn busy(node_id: i64) -> String {
    t!(
        "노드 {node_id}에서 이미 턴이 진행 중입니다. 끝난 뒤 다시 보내십시오.",
        node_id = node_id
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendFail {
    pub message: String,
    pub recorded: bool,
}

impl From<String> for SendFail {
    fn from(message: String) -> Self {
        SendFail {
            message,
            recorded: false,
        }
    }
}

pub struct Slot {
    runs: Arc<Mutex<HashMap<i64, Run>>>,
    ended: Arc<Changed>,
    node_id: i64,
    token: u64,
}

impl Slot {
    pub fn token(&self) -> u64 {
        self.token
    }

    pub(crate) fn node_id(&self) -> i64 {
        self.node_id
    }

    pub(crate) fn release(self) -> bool {
        self.free()
    }

    fn free(&self) -> bool {
        let mut runs = lock(&self.runs);
        if runs
            .get(&self.node_id)
            .is_some_and(|r| r.held == Some(self.token))
        {
            runs.remove(&self.node_id);
            self.ended.bump();
            true
        } else {
            false
        }
    }
}

impl std::fmt::Debug for Slot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Slot(노드 {}, {})", self.node_id, self.token)
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.free();
    }
}

#[derive(Default)]
struct Facts {
    auth: Option<AuthUse>,
    session_id: Option<String>,
    turn_id: Option<i64>,
    notebook: Option<String>,
    rules: Option<String>,
    guide: Option<String>,
    end: Option<TurnEnd>,
    cost_base: Option<f64>,
    cost_unread: bool,
    reads_only: bool,
    edits: Vec<FileEdit>,
    ok_tools: HashSet<String>,
    model: Option<String>,
    said_at: Option<Instant>,
    ended_at: Option<Instant>,
    down_at: Option<Instant>,
}

impl Facts {
    fn edited_paths(&self) -> Vec<String> {
        self.edits
            .iter()
            .filter(|e| self.ok_tools.contains(&e.tool_use_id))
            .map(|e| e.path.clone())
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    Started,
    Assistant {
        text: String,
        tools: usize,
        steps: Vec<words::Step>,
    },
    Draft(String),
    ToolDone {
        id: String,
        ok: bool,
    },
    Permission(Box<words::Asked>),
    Notices(Vec<String>),
    Finishing,
}

fn review_tail(answer: &str, note: Option<String>) -> Option<String> {
    note.filter(|v| answer.chars().count() * 2 < v.chars().count())
        .map(|v| {
            let head = v.trim_start().to_lowercase();
            if head.starts_with("검토 결과") || head.starts_with("review result") {
                v
            } else {
                t!("검토 결과:\n{text}", text = v)
            }
        })
}

#[cfg(test)]
mod review_tests {
    #[test]
    fn 판정이_없는_검토_답에만_덧붙인다() {
        let note = "1. 설정값이 15다: 맞음\n2. 앱을 다시 켜도 광고가 두 번 안 뜬다: 판단할 수 없음"
            .to_string();
        let tail =
            super::review_tail("결과를 정리해 알려 드리겠습니다.", Some(note.clone())).unwrap();
        assert!(tail.contains("2. 앱을 다시 켜도"), "{tail}");
        assert_eq!(super::review_tail(&note, Some(note.clone())), None);
        assert_eq!(super::review_tail("답", None), None);
    }
}

struct Run {
    control: Option<Arc<dyn Control>>,
    tools: Option<dendra_core::proto::TurnTools>,
    stop: Arc<AtomicBool>,
    via: Vec<i64>,
    unattended: bool,
    held: Option<u64>,
    card_actions: Vec<String>,
    review: Option<String>,
    tree: Option<Tree>,
    closed: bool,
    left: bool,
    refused: Vec<String>,
    said: crate::always::Said,
    seq: u64,
    asked: Option<String>,
}

fn run_seq() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

pub(crate) fn remember_worktrees(store: &Store) {
    let Ok(list) = store.worktrees() else {
        return;
    };
    let jobs: Vec<_> = list
        .iter()
        .filter_map(|w| worktree_dirs(store, w))
        .collect();
    par_each(jobs, HOLD_THREADS, |(top, g)| {
        let _ = dendra_core::isolate::hold(&top, g);
    });
}

const HOLD_THREADS: usize = 8;

pub(crate) fn par_each<T: Send>(items: Vec<T>, n: usize, f: impl Fn(T) + Sync) {
    let n = n.min(items.len());
    let queue = Mutex::new(items.into_iter());
    std::thread::scope(|s| {
        for _ in 0..n {
            s.spawn(|| {
                loop {
                    let next = queue.lock().unwrap_or_else(|e| e.into_inner()).next();
                    let Some(x) = next else { break };
                    f(x);
                }
            });
        }
    });
}

fn worktree_dirs(
    store: &Store,
    w: &dendra_core::store::WorktreeRecord,
) -> Option<(std::path::PathBuf, dendra_core::isolate::GitDirs)> {
    let id = w.git_id.as_ref()?;
    let svc = store.service(&w.service).ok()??;
    let g = dendra_core::isolate::git_dirs(Path::new(&svc.repo), id, Path::new(&w.path)).ok()?;
    Some((Path::new(&w.path).to_path_buf(), g))
}

pub(crate) fn remember_worktree(store: &Store, w: &dendra_core::store::WorktreeRecord) {
    if let Some((top, g)) = worktree_dirs(store, w) {
        let _ = dendra_core::isolate::hold(&top, g);
    }
}

const REFUSED_PREFIX: &str = "refused_card_dir:";

fn refuse_outside(store: &Store, data: &Path) -> Vec<String> {
    use dendra_core::isolate;
    if !cfg!(windows) || !data.is_dir() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut far = Vec::new();
    for w in store.worktrees().unwrap_or_default() {
        if isolate::card_place(data, Path::new(&w.path)) {
            continue;
        }
        if let Err(e) = store.set_setting(&format!("{REFUSED_PREFIX}{}", w.path), "1") {
            out.push(e);
        }
        far.push(w);
    }
    match far.as_slice() {
        [] => {}
        [w] => out.push(t!(
            "카드 작업 폴더로 적힌 {path}이(가) Dendra의 카드 자리 밖이라 쓰지 않습니다. 데이터 폴더를 옮겼다면 원래 자리로 \
             되돌리고 Dendra를 다시 시작하면 다시 씁니다. 아니면 예전 판에서 낮은 무결성 수준의 에이전트가 작업 폴더를 링크로 \
             바꿨을 수 있습니다. 그 폴더를 확인하고, 그 카드(노드 {node})를 다시 열면 카드 브랜치에서 작업 폴더를 새로 \
             만듭니다.",
            path = w.path,
            node = w.node_id
        )),
        [w, ..] => out.push(t!(
            "카드 작업 폴더 {n}개(예: {path})가 Dendra의 카드 자리 밖이라 쓰지 않습니다. 데이터 폴더를 옮겼다면 원래 자리로 \
             되돌리고 Dendra를 다시 시작하면 다시 씁니다. 아니면 예전 판에서 낮은 무결성 수준의 에이전트가 작업 폴더를 링크로 \
             바꿨을 수 있습니다. 그 폴더들을 확인하고, 그 카드들을 다시 열면 카드 브랜치에서 작업 폴더를 새로 만듭니다.",
            n = far.len(),
            path = w.path
        )),
    }
    for k in store.setting_keys(REFUSED_PREFIX).unwrap_or_default() {
        if let Some(p) = k.strip_prefix(REFUSED_PREFIX).filter(|p| !p.is_empty()) {
            if isolate::card_place(data, Path::new(p)) {
                let _ = store.remove_setting(&k);
                continue;
            }
            isolate::refuse(
                Path::new(p),
                &t!(
                    "카드 자리 밖의 폴더가 카드 작업 폴더로 적혀 있던 것이라 이 폴더에서는 세션도 git도 띄우지 않습니다: \
                     {path}. 카드를 다시 열어 새 세션에서 일하십시오. 데이터 폴더를 옮겼다면 원래 자리로 되돌리고 Dendra를 \
                     다시 시작하면 다시 씁니다.",
                    path = p
                ),
            );
        }
    }
    out
}

impl Drop for Sessions {
    fn drop(&mut self) {
        for w in self.store().worktrees().unwrap_or_default() {
            dendra_core::isolate::forget(Path::new(&w.path));
        }
    }
}

const MARK_PREFIX: &str = "shared_mark:";

fn mark_setting(key: &str) -> String {
    format!("{MARK_PREFIX}{key}")
}

pub(crate) fn revoke_service(
    repo: &Path,
    fresh: bool,
    get: impl Fn(&str) -> Option<String>,
    put: impl Fn(&str, &str) -> Result<(), String>,
) -> (dendra_core::isolate::Revoke, bool) {
    use dendra_core::isolate::{self, Revoke};
    let name = match isolate::mark_key(repo) {
        Ok(k) => mark_setting(&k),
        Err(e) => return (Revoke::Problem(e), false),
    };
    let before = get(&name).filter(|s| !s.is_empty());
    let load = if fresh { None } else { before.as_deref() };
    if let Err(e) = isolate::load_mark(repo, load) {
        return (Revoke::Problem(e), false);
    }
    let r = isolate::revoke_shared(repo);
    let after = isolate::mark_record(repo);
    let changed = after != before;
    if changed && let Err(e) = put(&name, after.as_deref().unwrap_or("")) {
        eprintln!(
            "dndr daemon: {}",
            t!(
                "서비스 저장소 {repo}의 거둔 기록을 적지 못했다(다음에 다시 거둔다): {e}",
                repo = repo.display(),
                e = e
            )
        );
    }
    (r, changed)
}

pub(crate) fn prune_marks(store: &Store) -> Result<usize, String> {
    use dendra_core::isolate;
    let keep: std::collections::HashSet<String> = store
        .services()?
        .iter()
        .filter_map(|s| isolate::mark_key(Path::new(&s.repo)).ok())
        .map(|k| mark_setting(&k))
        .collect();
    let mut n = 0;
    for name in store.setting_keys(MARK_PREFIX)? {
        if keep.contains(&name) {
            continue;
        }
        store.remove_setting(&name)?;
        if let Some(k) = name.strip_prefix(MARK_PREFIX) {
            isolate::forget_mark(k);
        }
        n += 1;
    }
    Ok(n)
}

pub(crate) fn revoke_shared_labels(store: &Store) -> Vec<String> {
    if let Err(e) = prune_marks(store) {
        eprintln!(
            "dndr daemon: {}",
            t!("남은 거둔 기록을 지우지 못했다: {e}", e = e)
        );
    }
    let Ok(services) = store.services() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for svc in services {
        let repo = Path::new(&svc.repo);
        if !repo.is_dir() {
            continue;
        }
        let (r, _) = revoke_service(
            repo,
            true,
            |k| store.setting(k).ok().flatten(),
            |k, v| store.set_setting(k, v),
        );
        if let Some(n) = r.notice() {
            out.push(t!(
                "서비스 {name}의 git 격리 확인: {e}",
                name = svc.name,
                e = n
            ));
        }
    }
    out
}

impl Sessions {
    pub fn new(store: Store, adapter: Box<dyn Adapter>, backup: Backup) -> Self {
        remember_worktrees(&store);
        let notices = revoke_shared_labels(&store);
        Sessions {
            store: Mutex::new(store),
            adapter,
            both: None,
            runs: Arc::new(Mutex::new(HashMap::new())),
            ended: Arc::default(),
            backup,
            worktrees: None,
            data: None,
            closing: AtomicBool::new(false),
            user_home: None,
            dndr: None,
            dndr_source: None,
            personal_seal: Mutex::new(None),
            notices,
            late_notices: Mutex::default(),
            onboarding: None,
            asks: Arc::new(Mutex::new(HashMap::new())),
            ask_wait: PERMISSION_WAIT,
            ask_threads: Arc::default(),
            limits: Default::default(),
            queue: Mutex::new(None),
            triggers_pending: std::sync::atomic::AtomicU32::new(0),
            schedules_pending: std::sync::atomic::AtomicU32::new(0),
            triggers_cents: std::sync::atomic::AtomicU64::new(0),
            schedules_cents: std::sync::atomic::AtomicU64::new(0),
            caps: Mutex::new(()),
            ready_lock: Mutex::new(()),
            revoke_backoff: Mutex::default(),
            done_said: Mutex::default(),
            done_given: Mutex::default(),
            rules_left: Mutex::default(),
            fold: FoldMode::default(),
            fold_rest: fold::REST_SECS,
        }
    }

    pub(crate) fn set_queue(&self, q: crate::unattended::Queue) {
        *lock(&self.queue) = Some(q);
    }

    pub(crate) fn enqueue(&self, job: crate::unattended::Job) -> Result<(), String> {
        let sent = match &*lock(&self.queue) {
            Some(q) => q
                .send(job)
                .map_err(|e| (e.0, t!("무인 실행 일꾼이 끝났습니다."))),
            None => Err((job, t!("무인 실행 일꾼이 없습니다."))),
        };
        sent.map_err(|(mut job, why)| {
            if let Some(slot) = job.slot.take() {
                drop(crate::delegate::Held::new(self, slot));
            }
            why.to_string()
        })
    }

    pub fn auth_for(&self, want: AuthWant) -> Result<AuthUse, String> {
        self.adapter.auth(want, &env_present)
    }

    #[cfg(test)]
    pub fn with_ask_wait(mut self, wait: Duration) -> Self {
        self.ask_wait = wait;
        self
    }

    pub fn with_data(mut self, dir: std::path::PathBuf) -> Self {
        let services = self.store().services().map(|s| !s.is_empty());
        if services.unwrap_or(false)
            && let Some(n) = dendra_core::isolate::low_rights_notice(&dir, None)
        {
            self.notices.push(n);
        }
        let outside = refuse_outside(&self.store(), &dir);
        for n in &outside {
            eprintln!("dndr daemon: {n}");
        }
        self.notices.extend(outside);
        self.data = Some(dir);
        self
    }

    #[cfg(test)]
    pub fn with_user_home(mut self, home: dendra_core::personal::scan::Home) -> Self {
        self.user_home = Some(home);
        self
    }

    pub fn with_dndr(mut self, exe: std::path::PathBuf) -> Self {
        self.dndr = Some(exe);
        self
    }

    pub fn with_dndr_source(mut self, exe: std::path::PathBuf) -> Self {
        self.dndr_source = Some(exe);
        self
    }

    pub(crate) fn reseal_personal(&self) {
        if let Some(data) = &self.data {
            let fp = dendra_core::law::fingerprint(&data.join("personal"));
            *self.personal_seal.lock().unwrap_or_else(|e| e.into_inner()) = Some(fp);
        }
    }

    fn check_law_files(&self, data: &Path, repo: Option<&Path>) -> (bool, Vec<String>) {
        let mut notes = Vec::new();
        let mut dndr_ok = true;
        if let Some(src) = &self.dndr_source
            && let Err(e) = dendra_core::personal::agent_bin(data, src)
        {
            dndr_ok = false;
            notes.push(t!(
                "에이전트의 dndr 자리(agent-bin)를 다시 맞추지 못해 이번 세션에는 dndr을 주지 않았습니다: {e}",
                e = e
            ));
        }
        let fp = dendra_core::law::fingerprint(&data.join("personal"));
        {
            let mut seal = self.personal_seal.lock().unwrap_or_else(|e| e.into_inner());
            match seal.as_ref() {
                None => *seal = Some(fp),
                Some(s) if *s != fp => notes.push(
                    t!(
                        "개인 항목 폴더(personal)가 Dendra 밖에서 바뀌었습니다. 에이전트가 고쳤을 수 있습니다. 개인 설정에서 \
                         확인하십시오(웹 화면 왼쪽 아래의 이름, 명령줄은 `dndr personal`. 개인 설정을 바꾸면 다시 잽니다)."
                    )
                    .into(),
                ),
                Some(_) => {}
            }
        }
        if let Some(repo) = repo {
            let out = dendra_core::git::run(
                repo,
                &[
                    "status",
                    "--porcelain",
                    "--",
                    "company",
                    "roles",
                    "board",
                    ".claude-plugin",
                    "hooks",
                    "skills",
                ],
                &dendra_core::git::Opts {
                    read_only: true,
                    ..dendra_core::git::Opts::new(std::time::Duration::from_secs(10))
                },
            );
            match out {
                Ok(o) if o.success && o.stdout.is_empty() => {}
                Ok(o) if o.success => notes.push(t!(
                    "지식 저장소의 회사 설정·역할·보드·skill에 커밋하지 않은 바뀜이 있습니다(에이전트가 고쳤을 수 있습니다): {files}",
                    files = o.stdout_text().lines().take(5).collect::<Vec<_>>().join(", ")
                )),
                _ => {}
            }
        }
        (dndr_ok, notes)
    }

    pub fn with_onboarding(
        mut self,
        onboarding: Option<std::sync::Arc<dyn crate::web::Onboarding>>,
    ) -> Self {
        self.onboarding = onboarding;
        self
    }

    pub fn onboarding(&self) -> Option<&std::sync::Arc<dyn crate::web::Onboarding>> {
        self.onboarding.as_ref()
    }

    pub fn with_notice(mut self, notice: String) -> Self {
        self.notices.push(notice);
        self
    }

    pub fn notices(&self) -> Vec<String> {
        let late = self
            .late_notices
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        self.notices.iter().cloned().chain(late).collect()
    }

    pub(crate) fn revoke_one(&self, repo: &Path) -> (dendra_core::isolate::Revoke, bool) {
        let out = revoke_service(
            repo,
            false,
            |k| self.store().setting(k).ok().flatten(),
            |k, v| self.store().set_setting(k, v),
        );
        lock(&self.revoke_backoff).after(repo, &out.0, Instant::now());
        out
    }

    pub(crate) fn retry_revoke(&self) {
        let Ok(services) = self.store().services() else {
            return;
        };
        for svc in services {
            let repo = Path::new(&svc.repo);
            if !repo.is_dir() || lock(&self.revoke_backoff).waiting(repo, Instant::now()) {
                continue;
            }
            let (r, changed) = self.revoke_one(repo);
            let tell = matches!(r, dendra_core::isolate::Revoke::Done(_))
                || (changed && matches!(r, dendra_core::isolate::Revoke::Problem(_)));
            if tell && let Some(n) = r.notice() {
                self.late_notices
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(t!(
                        "서비스 {name}의 git 격리 확인: {e}",
                        name = svc.name,
                        e = n
                    ));
            }
        }
    }

    pub(crate) fn note_review(&self, node_id: i64, text: String) {
        if let Some(r) = self.runs().get_mut(&node_id) {
            r.review = Some(text);
        }
    }

    pub(crate) fn note_card_action(&self, node_id: i64, text: String) {
        if let Some(r) = self.runs().get_mut(&node_id) {
            r.card_actions.push(text);
        }
    }

    pub fn data_dir(&self) -> Option<&Path> {
        self.data.as_deref()
    }

    pub(crate) fn repo_lang(&self) -> Lang {
        match self.knowledge_repo() {
            Ok(Some(r)) => lang::repo(&r),
            _ => lang::ui(),
        }
    }

    fn requester_of(&self, by: &RunBy) -> String {
        by.requester.clone().unwrap_or_else(|| self.me_name())
    }

    pub(crate) fn me_name(&self) -> String {
        self.knowledge_repo()
            .ok()
            .flatten()
            .and_then(|d| crate::who::person_name(&d))
            .unwrap_or_else(os_user)
    }

    pub fn knowledge_repo(&self) -> Result<Option<std::path::PathBuf>, String> {
        Ok(self
            .store()
            .setting(dendra_core::store::SETTING_KNOWLEDGE_REPO)?
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_dir()))
    }

    #[cfg(test)]
    pub(crate) fn test_turn_note(&self, node_id: i64, cwd: &Path) -> String {
        self.profile(
            "claude",
            node_id,
            cwd,
            false,
            true,
            Some("이어서 해 줘"),
            true,
            false,
        )
        .unwrap()
        .0
        .turn_note
        .unwrap_or_default()
    }

    #[allow(clippy::too_many_arguments)]
    fn profile(
        &self,
        agent: &str,
        node_id: i64,
        cwd: &Path,
        unattended: bool,
        web: bool,
        said: Option<&str>,
        fresh: bool,
        no_tools: bool,
    ) -> Result<Profiled, String> {
        if crate::hr::look::is_look(self, node_id) {
            return Ok((crate::hr::look::profile(), Vec::new(), None, None, None));
        }
        let Some(data) = &self.data else {
            return Ok((SessionProfile::default(), Vec::new(), None, None, None));
        };
        let mut mark = None;
        let mut rules_mark = None;
        let mut guide_mark = None;
        let repo = self.knowledge_repo()?;
        let home = match &self.user_home {
            Some(h) => Some(h.clone()),
            None => dendra_core::personal::scan::Home::from_env().ok(),
        };
        let (dndr_ok, mut law_notes) = self.check_law_files(data, repo.as_deref());
        let law = self.role_law(node_id, repo.as_deref());
        let api = self.dndr.as_ref().filter(|_| dndr_ok).map(|exe| {
            let (works, reviews) = crate::cards::roles_of(self, node_id);
            let works = if crate::split::holds(self, node_id) {
                Vec::new()
            } else {
                works
            };
            let review_checks = if law.review_may_check() {
                reviews.iter().map(|(n, _)| *n).collect()
            } else {
                Vec::new()
            };
            let works_waiting = crate::cards::waiting_works(self, &works);
            let works_review = crate::cards::review_works(self, &works);
            let review_briefs = crate::cards::review_briefs(self, &reviews);
            let works_proposed = crate::cards::proposed_works(self, &works_waiting);
            let works_conditions = crate::cards::works_conditions(self, &works);
            let mut seen = crate::cards::seen_lines(self, &works);
            seen.extend(crate::cards::seen_lines(self, &reviews));
            let scope = crate::cards::service_scope(self, node_id);
            let mut asked = Asked::default();
            for (_, t) in works.iter().chain(&reviews) {
                asked.job.add(t, 1.0);
            }
            for c in works_conditions.iter().flat_map(|(_, c)| c) {
                asked.job.add(&c.text, 1.0);
            }
            if works.is_empty() && reviews.is_empty() {
                for t in crate::cards::titles_of(self, node_id) {
                    asked.job.add(&t, 1.0);
                }
            }
            if let Some(m) = said {
                asked.job.add_message(m);
                asked.message.add_message(m);
            }
            let reply = said.map(|m| {
                use dendra_core::personal::{Reply, reply_for};
                let company = match repo.as_deref().map(dendra_core::lang::repo) {
                    Some(dendra_core::lang::Lang::En) => Reply::Theirs,
                    _ => Reply::Ko,
                };
                reply_for(m, company)
            });
            let unlisted = match (said, repo.as_deref()) {
                (Some(m), Some(r)) if !unattended => dendra_core::personal::facts::unlisted_values(
                    m,
                    &dendra_core::personal::facts::committed(r),
                ),
                _ => Vec::new(),
            };
            let trials = match (said, repo.as_deref()) {
                (Some(m), Some(r)) if !unattended => {
                    use dendra_core::personal::facts;
                    facts::unlisted_trials(m, &facts::committed_at(r, facts::TRIED_PATH))
                }
                _ => Vec::new(),
            };
            let refused = self
                .store()
                .setting(&crate::done_mark::refused_key(node_id))
                .ok()
                .flatten()
                .filter(|v| !v.is_empty());
            dendra_core::personal::LocalApi {
                unlisted,
                trials,
                refused,
                rules_changed: repo.as_deref().and_then(|r| {
                    let (block, seen) = self.rules_for(data, r, agent, node_id, cwd, fresh, &scope);
                    rules_mark = seen;
                    let applies = web || !works.is_empty();
                    let (guide, seen) =
                        self.guide_for(dendra_core::lang::repo(r), agent, node_id, applies, fresh);
                    guide_mark = seen;
                    match (guide, block) {
                        (Some(g), Some(b)) => Some(format!("{g}{b}")),
                        (g, b) => g.or(b),
                    }
                }),
                reply,
                notebook: repo.as_deref().map(|r| {
                    let (block, seen) = self.notebook_for(
                        r,
                        agent,
                        node_id,
                        &asked,
                        &pickable(data, r, cwd, &scope),
                    );
                    mark = seen;
                    block
                }),
                dndr: exe.clone(),
                data: data.clone(),
                node: node_id,
                scope,
                works,
                reviews,
                review_checks,
                unattended,
                no_tools,
                asks: web,
                works_waiting,
                review_briefs,
                web,
                works_review,
                works_proposed,
                works_conditions,
                seen,
                questions: repo
                    .as_deref()
                    .is_some_and(|r| r.join(".dendra").join("onboarding.json").is_file()),
            }
        });
        let (profile, mut notes) = dendra_core::personal::compose_full(
            data,
            repo.as_deref(),
            agent,
            home.as_ref(),
            Some(cwd),
            api.as_ref(),
            Some(&law),
        )?;
        notes.append(&mut law_notes);
        Ok((profile, notes, mark, rules_mark, guide_mark))
    }

    #[allow(clippy::too_many_arguments)]
    fn rules_for(
        &self,
        data: &Path,
        repo: &Path,
        agent: &str,
        node_id: i64,
        cwd: &Path,
        fresh: bool,
        scope: &dendra_core::personal::rules_note::Scope,
    ) -> (Option<String>, Option<String>) {
        use dendra_core::personal::rules_note::{self, Versions};
        if agent != "claude" {
            return (None, None);
        }
        let cwd_is_repo = dendra_core::paths::final_path(cwd)
            .ok()
            .zip(dendra_core::paths::final_path(repo).ok())
            .is_some_and(|(a, b)| a == b);
        let Ok((rules, scope)) = rules_note::session_rules(data, repo, scope, cwd_is_repo) else {
            return (None, None);
        };
        let now = rules_note::versions(&rules);
        let (session, started, parent) = {
            let st = self.store();
            let node = st.get_node(node_id).ok().flatten();
            (
                node.as_ref().and_then(|n| n.native_session_id.clone()),
                !fresh && st.session_started(node_id).unwrap_or(false),
                node.filter(|n| !fresh && n.fork_point.is_some())
                    .and_then(|n| n.parent_id),
            )
        };
        let Some(session) = session else {
            return (None, None);
        };
        let load = |node: i64| -> Option<RulesSeen> {
            let v = self.store().setting(&rules_key(node)).ok().flatten()?;
            serde_json::from_str(&v).ok()
        };
        if !started {
            let base = match parent {
                Some(p) => {
                    let from = self.forked_from(p, node_id);
                    load(p)
                        .filter(|x| from.as_ref().is_none_or(|f| *f == x.s))
                        .map_or_else(Versions::new, |s| s.base)
                }
                None => now.clone(),
            };
            let first = RulesSeen {
                s: session.clone(),
                told: base.clone(),
                base,
                quiet: 0,
                k: true,
            };
            if let Ok(v) = serde_json::to_string(&first) {
                let _ = self.store().set_setting(&rules_key(node_id), &v);
            }
            if parent.is_none() {
                let since = self
                    .folding(node_id)
                    .then(|| self.store().first_turn_epoch(node_id).ok().flatten())
                    .flatten()
                    .and_then(|t| rules_note::versions_before(data, repo, t))
                    .and_then(|base| {
                        rules_note::since(dendra_core::lang::repo(repo), &rules, &base, &scope)
                    });
                return (since, None);
            }
        }
        let mut seen = load(node_id)
            .filter(|x| x.s == session)
            .unwrap_or_else(|| RulesSeen {
                s: session.clone(),
                ..RulesSeen::default()
            });
        if seen.base.is_empty() && !seen.k && started {
            let at = self.store().first_turn_epoch(parent.unwrap_or(node_id));
            if let Ok(Some(t)) = at
                && let Some(base) = rules_note::versions_before(data, repo, t - 5)
            {
                if seen.told.is_empty() {
                    seen.told = base.clone();
                }
                seen.base = base;
            }
        }
        let again = seen.told == now && seen.quiet + 1 >= NOTEBOOK_AGAIN;
        let block = if seen.told != now || again {
            rules_note::block(
                dendra_core::lang::repo(repo),
                cwd_is_repo.then_some(repo),
                &rules,
                &seen.base,
                &seen.told,
                &scope,
            )
        } else {
            None
        };
        seen.quiet = if block.is_some() || seen.told != now {
            0
        } else {
            seen.quiet + 1
        };
        seen.told = now;
        (block, serde_json::to_string(&seen).ok())
    }

    fn guide_for(
        &self,
        l: Lang,
        agent: &str,
        node_id: i64,
        applies: bool,
        fresh: bool,
    ) -> (Option<String>, Option<String>) {
        use dendra_core::personal::facts::version;
        if agent != "claude" {
            return (None, None);
        }
        let (session, started, parent) = {
            let st = self.store();
            let node = st.get_node(node_id).ok().flatten();
            (
                node.as_ref().and_then(|n| n.native_session_id.clone()),
                !fresh && st.session_started(node_id).unwrap_or(false),
                node.filter(|n| !fresh && n.fork_point.is_some())
                    .and_then(|n| n.parent_id),
            )
        };
        let Some(session) = session else {
            return (None, None);
        };
        let load = |node: i64| -> Option<GuideSeen> {
            let v = self.store().setting(&guide_key(node)).ok().flatten()?;
            serde_json::from_str(&v).ok()
        };
        let guide = dendra_core::personal::finish_guide(l);
        let now = if applies {
            version(&guide)
        } else {
            String::new()
        };
        let save = |s: &GuideSeen| serde_json::to_string(s).ok();
        if !started {
            let base = match parent {
                Some(p) => {
                    let from = self.forked_from(p, node_id);
                    load(p)
                        .filter(|x| from.as_ref().is_none_or(|f| *f == x.s))
                        .map_or_else(String::new, |s| s.base)
                }
                None => now.clone(),
            };
            let first = GuideSeen {
                s: session.clone(),
                told: base.clone(),
                base,
                quiet: 0,
            };
            if let Some(v) = save(&first) {
                let _ = self.store().set_setting(&guide_key(node_id), &v);
            }
            if parent.is_none() {
                return (None, None);
            }
        }
        if !applies {
            return (None, None);
        }
        let mut seen = load(node_id)
            .filter(|x| x.s == session)
            .unwrap_or_else(|| GuideSeen {
                s: session.clone(),
                ..GuideSeen::default()
            });
        let again = seen.told == now && seen.base != now && seen.quiet + 1 >= NOTEBOOK_AGAIN;
        let send = seen.told != now || again;
        seen.quiet = if send { 0 } else { seen.quiet + 1 };
        seen.told = now;
        (
            send.then(|| dendra_core::personal::rules_note::guide_block(l, &guide)),
            save(&seen),
        )
    }

    fn notebook_for(
        &self,
        repo: &Path,
        agent: &str,
        node_id: i64,
        asked: &Asked,
        rules: &std::collections::HashSet<String>,
    ) -> (String, Option<String>) {
        use dendra_core::personal::{facts, index};
        let l = dendra_core::lang::repo(repo);
        let facts_text = facts::committed(repo);
        let tried_text = dendra_core::personal::links::marked(
            l,
            &facts::committed_at(repo, facts::TRIED_PATH),
            &facts::committed_at(repo, dendra_core::personal::links::CHANGES_PATH),
        );
        let kb = index::of(repo).unwrap_or_else(|e| {
            eprintln!("dndr daemon: {e}");
            Default::default()
        });
        let (mine, service) = crate::cards::mine_of(self, node_id);
        let whose = dendra_core::personal::compose::whose_note(
            l,
            &self.role_law(node_id, Some(repo)),
            service.as_deref(),
        );
        let places = if service.is_none() && !mine.is_empty() {
            let all = self.store().services().unwrap_or_default();
            let all: Vec<_> = all.into_iter().map(|s| (s.name, s.repo)).collect();
            dendra_core::personal::compose::places_note(l, &all)
        } else {
            String::new()
        };
        let old = crate::cards::behind(self, node_id).map_or_else(String::new, |(at, n)| {
            dendra_core::personal::compose::original_note(l, &at, n)
        });
        let papers = crate::curator::linked::papers_for(
            self,
            repo,
            node_id,
            (!mine.is_empty(), service.as_deref()),
        );
        let papers_mark = format!("~{}", facts::version(&papers));
        let pool = index::Scope {
            service,
            rules: Some(rules.clone()),
            mine: mine.into_iter().collect(),
        };
        if let Ok(mut m) = self.rules_left.lock() {
            let mut left: Vec<String> = rules.iter().cloned().collect();
            left.sort();
            m.insert(node_id, left);
        }
        let start = kb.start(l, &asked.job, &pool);
        let (book_note, tried_note) = (start.book, start.tried);
        let (book, tried) = (&book_note.text, &tried_note.text);
        let (seen, since) = if agent == "claude" {
            self.notebook_seen(node_id)
        } else {
            (None, crate::cards::Since::Start)
        };
        let join = |parts: &[&str]| -> String {
            let mut out = String::new();
            for p in parts.iter().filter(|p| !p.is_empty()) {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str(p);
            }
            out
        };
        let company = facts::company_name(&facts::committed_at(repo, "company/profile.md"));
        let person = crate::who::person_name(repo);
        let work = crate::duty::of(repo, self.data_dir());
        let names = facts::names_note(
            l,
            company.as_deref(),
            person.as_deref(),
            work.as_deref(),
            &join(&[book, tried]),
        );
        let mut whole = join(&[&names, &whose, &places, &kb.other_lines(&pool)]);
        for f in facts::parse(&facts_text)
            .iter()
            .chain(&facts::parse(&tried_text))
        {
            whole.push('\n');
            whole.push_str(&f.line());
            if let Some(o) = &f.owner {
                whole.push_str(o);
            }
        }
        let now = facts::version(&whole);
        let again =
            !matches!(&seen, Some((h, _, quiet)) if *h == now && quiet + 1 < NOTEBOOK_AGAIN);
        let ranked: Vec<u32> = match since {
            crate::cards::Since::Start => Vec::new(),
            _ => kb
                .rank(std::slice::from_ref(&asked.job), &pool)
                .into_iter()
                .filter_map(|i| kb.items[i].card)
                .collect(),
        };
        let crate::cards::GivenDone {
            given,
            news,
            left,
            all: finished_all,
        } = crate::cards::finished_numbers(self, node_id, &start.done, &ranked, again, &since);
        if let Ok(mut m) = self.done_given.lock() {
            m.insert(
                node_id,
                given.iter().chain(&news).map(|f| f.number).collect(),
            );
        }
        let finished = if start.over {
            dendra_core::personal::done::note_near(l, &given)
        } else {
            dendra_core::personal::done::note(l, &given)
        };
        let block = join(&[
            &names,
            &whose,
            &places,
            book,
            tried,
            &finished,
            &start.more,
            &start.toc,
        ]);
        let mut told: std::collections::HashSet<i64> = seen
            .iter()
            .flat_map(|(_, marks, _)| marks)
            .filter_map(|m| m.strip_prefix('%')?.parse().ok())
            .collect();
        let open = crate::cards::waiting_for(self, node_id, &asked.job, &told);
        told.extend(open.iter().map(|(id, _)| *id));
        let open: Vec<_> = open.into_iter().map(|(_, f)| f).collect();
        let open = dendra_core::personal::done::waiting(l, &open);
        let known = seen
            .iter()
            .any(|(_, marks, _)| marks.contains(&papers_mark));
        let open = if known { open } else { join(&[&papers, &open]) };
        if agent != "claude" {
            return (join(&[&block, &open, &old]), None);
        }
        let sent: Vec<String> = book_note
            .shown
            .iter()
            .chain(&tried_note.shown)
            .chain(&start.others)
            .cloned()
            .collect();
        let over = start.over;
        let value = |marks: &[String], quiet: u32| {
            let mut v = now.clone();
            for n in [0].iter().chain(&finished_all) {
                v.push_str(&format!(",#{n}"));
            }
            let mut told: Vec<i64> = told.iter().copied().collect();
            told.sort_unstable();
            for n in &told[told.len().saturating_sub(200)..] {
                v.push_str(&format!(",%{n}"));
            }
            if known || !papers.is_empty() {
                v.push_str(&format!(",{papers_mark}"));
            }
            if over {
                let marks: Vec<&String> = marks
                    .iter()
                    .filter(|m| !m.starts_with(['%', '~']))
                    .collect();
                let from = marks.len().saturating_sub(2000);
                for m in &marks[from..] {
                    v.push(',');
                    v.push_str(m);
                }
            }
            Some(format!("{v}:{quiet}"))
        };
        let tell = dendra_core::personal::done::news(l, &news, left);
        match seen {
            Some((h, mut marks, quiet))
                if h == now && (block.is_empty() || quiet + 1 < NOTEBOOK_AGAIN) =>
            {
                let more = if over {
                    kb.later(l, &asked.message, &pool, &marks)
                } else {
                    Default::default()
                };
                marks.extend(more.shown);
                (
                    join(&[&tell, &open, &more.text, &old]),
                    value(&marks, quiet + 1),
                )
            }
            Some((h, ..)) if block.is_empty() && h != now => {
                (join(&[&facts::emptied(l), &open, &old]), value(&[], 0))
            }
            Some((h, ..)) if facts::parse(&facts_text).is_empty() && h != now => (
                join(&[&format!("{}{block}", facts::emptied(l)), &open, &old]),
                value(&sent, 0),
            ),
            _ => (join(&[&block, &tell, &open, &old]), value(&sent, 0)),
        }
    }

    #[allow(clippy::type_complexity)]
    fn notebook_seen(
        &self,
        node_id: i64,
    ) -> (Option<(String, Vec<String>, u32)>, crate::cards::Since) {
        use crate::cards::Since;
        let folded = !self.folded_sessions(node_id).is_empty();
        let store = self.store();
        let session = store
            .get_node(node_id)
            .ok()
            .flatten()
            .and_then(|n| n.native_session_id);
        let old = store
            .setting(&notebook_key(node_id))
            .ok()
            .flatten()
            .and_then(|v| {
                let mut p = v.rsplitn(3, ':');
                let quiet: u32 = p.next()?.parse().ok()?;
                let mut h = p.next()?.split(',').map(String::from);
                let ver = h.next()?;
                let same = session.as_deref() == p.next();
                let (cards, marks): (Vec<_>, Vec<_>) = h.partition(|m| m.starts_with('#'));
                let known: Option<std::collections::HashSet<u32>> = (!cards.is_empty())
                    .then(|| cards.iter().filter_map(|c| c[1..].parse().ok()).collect());
                Some((same, (ver, marks, quiet), known))
            });
        let after = |known| {
            let day = store.first_turn_day(node_id).ok().flatten();
            day.map_or(Since::Start, |d| Since::After(d, known))
        };
        match old {
            Some((true, seen, Some(known))) => (Some(seen), Since::Known(known)),
            Some((true, seen, None)) => (Some(seen), after(None)),
            Some((false, _, known)) if folded => (None, after(known)),
            None if folded => (None, after(None)),
            _ => (None, Since::Start),
        }
    }

    pub(crate) fn os_wall_of(
        &self,
        node_id: i64,
        g: dendra_core::law::Grants,
    ) -> Option<(String, bool)> {
        use dendra_core::law;
        if !g.run {
            return None;
        }
        let node = self.store().get_node(node_id).ok().flatten()?;
        let agent = node
            .provider
            .clone()
            .unwrap_or_else(|| self.adapter.provider().to_string());
        if !cfg!(windows) {
            if agent != "claude" {
                let t = dendra_core::lang::text(dendra_core::lang::ui(), law::CODEX_NO_WALL);
                return Some((t.to_string(), false));
            }
            return law::os_wall(g).map(|t| (t, false));
        }
        if agent != "claude" {
            return Some((
                dendra_core::lang::text(dendra_core::lang::ui(), law::CODEX_WALL).to_string(),
                false,
            ));
        }
        let why = match (&self.data, &node.cwd) {
            (Some(data), Some(cwd)) => {
                let home = match &self.user_home {
                    Some(h) => Some(h.clone()),
                    None => dendra_core::personal::scan::Home::from_env().ok(),
                };
                match home {
                    Some(h) => {
                        let repo = self.knowledge_repo().ok().flatten();
                        dendra_core::isolate::plan(
                            data,
                            repo.as_deref(),
                            Path::new(cwd),
                            &h.claude.join("projects"),
                        )
                        .err()
                    }
                    None => Some(t!("홈 폴더를 모름").into()),
                }
            }
            (None, _) => Some(t!("데이터 폴더를 모름").into()),
            (_, None) => Some(t!("아직 세션이 없어 작업 폴더를 모름").into()),
        };
        match why {
            None => law::os_wall(g).map(|t| (t, false)),
            Some(why) => Some((
                format!(
                    "{}: {why}",
                    dendra_core::lang::text(dendra_core::lang::ui(), law::NO_LOW)
                ),
                true,
            )),
        }
    }

    pub(crate) fn import_card(&self, cwd: &Path) -> Option<String> {
        let (rec, repo) = {
            let store = self.store();
            let rec = store
                .worktrees()
                .ok()?
                .into_iter()
                .find(|w| cwd.starts_with(&w.path))?;
            let repo = store.service(&rec.service).ok()??.repo;
            (rec, repo)
        };
        let repo = Path::new(&repo);
        if !repo.is_dir() {
            return None;
        }
        dendra_core::worktree::import(repo, Path::new(&rec.path), &rec.branch)
            .err()
            .map(|e| {
                t!(
                    "카드 브랜치를 서비스 저장소로 가져오지 못했습니다(합치기 전에 확인하십시오): {e}",
                    e = e
                )
            })
    }

    pub(crate) fn release_low(&self, worktree: &Path) -> Vec<String> {
        let Some(data) = &self.data else {
            return Vec::new();
        };
        let home = match &self.user_home {
            Some(h) => Some(h.clone()),
            None => dendra_core::personal::scan::Home::from_env().ok(),
        };
        match home {
            Some(h) => dendra_core::isolate::release(data, worktree, &h.claude.join("projects")),
            None => Vec::new(),
        }
    }

    pub(crate) fn role_law(&self, node_id: i64, repo: Option<&Path>) -> dendra_core::law::NodeLaw {
        use dendra_core::law::NodeLaw;
        let Some(repo) = repo else {
            return match self
                .store()
                .setting(dendra_core::store::SETTING_KNOWLEDGE_REPO)
            {
                Ok(None) => NodeLaw::no_role(),
                Ok(Some(p)) => NodeLaw::closed(&t!("지식 저장소 폴더가 없음: {p}", p = p)),
                Err(e) => NodeLaw::closed(&t!("설정을 읽지 못함: {e}", e = e)),
            };
        };
        match crate::cards::work_roles(self, node_id) {
            Err(why) => NodeLaw::closed(&why),
            Ok(names) => match crate::cards::reviews_any(self, node_id) {
                Err(why) => NodeLaw::closed(&why),
                Ok(true) => NodeLaw::review_as(
                    crate::cards::review_role_dir(self, node_id)
                        .map(|d| dendra_core::law::role_in_dir(repo, &d)),
                ),
                Ok(false) => crate::split::law_of(self, node_id, repo)
                    .unwrap_or_else(|| NodeLaw::of(repo, &names).unwrap_or_else(NodeLaw::no_role)),
            },
        }
    }

    pub fn with_worktrees(mut self, dir: std::path::PathBuf) -> Self {
        self.worktrees = Some(dir);
        self
    }

    pub fn worktrees_root(&self) -> Option<&Path> {
        self.worktrees.as_deref()
    }

    pub fn running_nodes(&self) -> Vec<i64> {
        self.runs().keys().copied().collect()
    }

    #[cfg(test)]
    pub(crate) fn test_asked(&self, node_id: i64, text: &str) {
        self.test_running(node_id, true);
        if let Some(r) = self.runs().get_mut(&node_id) {
            r.asked = Some(text.into());
        }
    }

    #[cfg(test)]
    pub(crate) fn test_rules(
        &self,
        data: &Path,
        repo: &Path,
        node_id: i64,
        cwd: &Path,
    ) -> Option<String> {
        let scope = crate::cards::service_scope(self, node_id);
        let (block, seen) = self.rules_for(data, repo, "claude", node_id, cwd, false, &scope);
        if let Some(v) = seen {
            let _ = self.store().set_setting(&rules_key(node_id), &v);
        }
        block
    }

    #[cfg(test)]
    pub(crate) fn test_guide(&self, l: Lang, node_id: i64, applies: bool) -> Option<String> {
        let (block, seen) = self.guide_for(l, "claude", node_id, applies, false);
        if let Some(v) = seen {
            let _ = self.store().set_setting(&guide_key(node_id), &v);
        }
        block
    }

    #[cfg(test)]
    pub(crate) fn test_fresh(
        &self,
        data: &Path,
        repo: &Path,
        node_id: i64,
    ) -> (Option<String>, Option<String>) {
        let scope = crate::cards::service_scope(self, node_id);
        let rules = self
            .rules_for(data, repo, "claude", node_id, repo, true, &scope)
            .0;
        let guide = self.guide_for(Lang::Ko, "claude", node_id, true, true).0;
        (rules, guide)
    }

    #[cfg(test)]
    pub(crate) fn test_notebook(
        &self,
        repo: &Path,
        agent: &str,
        node_id: i64,
    ) -> (String, Option<String>) {
        self.notebook_for(repo, agent, node_id, &Asked::default(), &Default::default())
    }

    #[cfg(test)]
    pub(crate) fn test_notebook_said(
        &self,
        repo: &Path,
        node_id: i64,
        said: &str,
    ) -> (String, Option<String>) {
        let mut asked = Asked::default();
        asked.job.add_message(said);
        asked.message.add_message(said);
        self.notebook_for(repo, "claude", node_id, &asked, &Default::default())
    }

    #[cfg(test)]
    pub(crate) fn test_saw_notebook(&self, node_id: i64, session: &str, version: &str) {
        let _ = self
            .store()
            .set_setting(&notebook_key(node_id), &format!("{session}:{version}"));
    }

    #[cfg(test)]
    pub(crate) fn test_running(&self, node_id: i64, on: bool) {
        if !on {
            self.runs().remove(&node_id);
            return;
        }
        let run = Run {
            control: None,
            tools: None,
            stop: Arc::new(AtomicBool::new(false)),
            via: Vec::new(),
            unattended: false,
            held: None,
            card_actions: Vec::new(),
            tree: None,
            closed: false,
            review: None,
            left: false,
            refused: Vec::new(),
            said: Default::default(),
            seq: run_seq(),
            asked: None,
        };
        self.runs().insert(node_id, run);
    }

    #[cfg(test)]
    pub(crate) fn test_left(&self, node_id: i64) {
        if !self.is_running(node_id) {
            self.test_running(node_id, true);
        }
        if let Some(r) = self.runs().get_mut(&node_id) {
            r.left = true;
        }
    }

    pub fn is_running(&self, node_id: i64) -> bool {
        self.runs().contains_key(&node_id)
    }

    pub fn run_tree(&self, node_id: i64) -> Option<Tree> {
        self.runs().get(&node_id).and_then(|r| r.tree)
    }

    pub fn tree_reserved(&self, root: i64) -> u64 {
        self.runs()
            .values()
            .filter_map(|r| r.tree.filter(|t| t.root == root).and_then(|t| t.budget))
            .sum()
    }

    pub(crate) fn set_run_tree(&self, node_id: i64, tree: Tree) {
        if let Some(r) = self.runs().get_mut(&node_id)
            && r.tree.is_none()
        {
            r.tree = Some(tree);
        }
    }

    pub fn runs_below(&self, node_id: i64) -> Vec<i64> {
        let mut out: Vec<i64> = self
            .runs()
            .iter()
            .filter(|(n, r)| **n != node_id && r.via.contains(&node_id))
            .map(|(n, _)| *n)
            .collect();
        out.sort_unstable();
        out
    }

    pub fn change_mark(&self) -> u64 {
        let _runs = self.runs();
        self.ended.generation.load(Ordering::SeqCst)
    }

    pub fn wait_change(&self, mark: u64, step: Duration) {
        let runs = self.runs();
        if self.ended.generation.load(Ordering::SeqCst) != mark {
            return;
        }
        drop(self.ended.cv.wait_timeout(runs, step));
    }

    pub fn notify_change(&self) {
        let _runs = self.runs();
        self.ended.bump();
    }

    pub fn turn_chain_of(&self, peer: &dendra_core::ipc::Peer) -> Option<Vec<i64>> {
        let runs: Vec<(i64, Vec<i64>, Arc<dyn Control>)> = self
            .runs()
            .iter()
            .filter_map(|(n, r)| Some((*n, r.via.clone(), Arc::clone(r.control.as_ref()?))))
            .collect();
        for (node, via, control) in runs {
            if control.holds(peer)? {
                let mut out = vec![node];
                out.extend(via.into_iter().filter(|n| *n != node));
                return Some(out);
            }
        }
        if peer.is_low() {
            return None;
        }
        peer.alive().then(Vec::new)
    }

    pub fn turn_tools(&self, node: Option<i64>) -> Result<dendra_core::proto::TurnTools, String> {
        let runs = self.runs();
        node.and_then(|n| runs.get(&n))
            .filter(|r| !r.stop.load(Ordering::SeqCst))
            .and_then(|r| r.tools.clone())
            .ok_or_else(|| {
                t!("파일 고치기와 명령 실행은 그 권한을 받아 도는 Codex 턴 안에서만 됩니다.").into()
            })
    }

    pub(crate) fn hold(&self, node_id: i64, by: &RunBy) -> Result<Slot, String> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let unattended = by.cause != "person" || self.chain_unattended(&by.via);
        let mut runs = self.runs();
        if runs.contains_key(&node_id) {
            return Err(busy(node_id));
        }
        let token = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        runs.insert(
            node_id,
            Run {
                control: None,
                tools: None,
                stop: Arc::new(AtomicBool::new(false)),
                via: by.via.clone(),
                unattended,
                held: Some(token),
                card_actions: Vec::new(),
                closed: false,
                review: None,
                left: false,
                refused: Vec::new(),
                said: Default::default(),
                tree: by.tree,
                seq: run_seq(),
                asked: None,
            },
        );
        Ok(Slot {
            runs: Arc::clone(&self.runs),
            ended: Arc::clone(&self.ended),
            node_id,
            token,
        })
    }

    pub(crate) fn record_not_started(
        &self,
        node_id: i64,
        message: &str,
        by: &RunBy,
        why: &str,
    ) -> Result<i64, String> {
        let store = self.store();
        let entry = NewLedgerEntry {
            requested_at: store.now()?,
            request: message.to_string(),
            requester: self.requester_of(by),
            node_id,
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
            result_text: why.to_string(),
            run: LedgerRun {
                auth: None,
                auth_env: None,
                cause: by.cause.to_string(),
                cause_ref: by.cause_ref.clone(),
                model: None,
            },
            card_actions: Vec::new(),
        };
        store.add_ledger(&entry)
    }

    pub fn turn_request(&self, node: i64) -> Option<String> {
        self.runs().get(&node).and_then(|r| r.asked.clone())
    }

    pub(crate) fn chain_of(&self, node: i64) -> Vec<i64> {
        let via = self.runs().get(&node).map(|r| r.via.clone());
        std::iter::once(node)
            .chain(via.into_iter().flatten().filter(|n| *n != node))
            .collect()
    }

    pub fn chain_unattended(&self, chain: &[i64]) -> bool {
        let runs = self.runs();
        chain
            .iter()
            .any(|n| runs.get(n).is_some_and(|r| r.unattended))
    }

    pub fn store(&self) -> MutexGuard<'_, Store> {
        lock(&self.store)
    }

    fn runs(&self) -> MutexGuard<'_, HashMap<i64, Run>> {
        lock(&self.runs)
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn any_turn(&self) -> bool {
        !self.runs().is_empty()
    }

    pub fn start(&self, node_id: i64, cwd: &str) -> Result<Node, String> {
        let dir = Path::new(cwd);
        if !dir.is_absolute() {
            return Err(t!("작업 폴더는 절대 경로여야 합니다: {cwd}", cwd = cwd));
        }
        if !dir.is_dir() {
            return Err(t!("작업 폴더가 없습니다: {cwd}", cwd = cwd));
        }
        let real = match &self.data {
            Some(data) => dendra_core::isolate::session_dir(data, dir)?,
            None => paths::final_path(dir).map_err(|e| {
                t!(
                    "작업 폴더의 최종 경로를 얻을 수 없습니다: {cwd}: {e}",
                    cwd = cwd,
                    e = e
                )
            })?,
        };
        let dir = real;
        let dir = dir.to_str().ok_or_else(|| {
            t!(
                "작업 폴더 경로가 UTF-8이 아닙니다: {path}",
                path = dir.display()
            )
        })?;
        let node = self.store().attach_session(
            node_id,
            self.adapter.provider(),
            &new_session_id(),
            dir,
        )?;
        if self.both.is_none() {
            return Ok(node);
        }
        let _ = self.settle(node_id, &TurnOptions::default());
        Ok(self.store().get_node(node_id)?.unwrap_or(node))
    }

    pub fn fork(
        &self,
        node_id: i64,
        title: &str,
        kind: Option<&str>,
        at: Option<&str>,
    ) -> Result<Node, String> {
        self.store()
            .fork_node(node_id, kind, title, at, &new_session_id())
    }

    pub fn show(&self, node_id: i64) -> Result<SessionInfo, String> {
        let (node, turns, messages) = {
            let st = self.store();
            let node = st
                .get_node(node_id)?
                .ok_or_else(|| t!("노드 {n}이 없습니다.", n = node_id))?;
            (node, st.turns(node_id)?, st.assistant_messages(node_id)?)
        };
        let running_pid = self
            .runs()
            .get(&node_id)
            .and_then(|r| r.control.as_ref().map(|c| c.pid()));
        Ok(SessionInfo {
            node,
            running_pid,
            turns,
            messages,
        })
    }

    pub fn interrupt(&self, node_id: i64) -> Result<(), String> {
        let control = self.running_control(node_id)?;
        control
            .interrupt()
            .map_err(|e| t!("중단 요청을 보낼 수 없습니다: {e}", e = e))
    }

    pub fn stop(&self, node_id: i64) -> Result<(), String> {
        let deadline = Instant::now() + SPAWN_WAIT;
        let mut first = true;
        let control = loop {
            {
                let runs = self.runs();
                match runs.get(&node_id) {
                    Some(run) => {
                        run.stop.store(true, Ordering::SeqCst);
                        if let Some(c) = &run.control {
                            break Arc::clone(c);
                        }
                    }
                    None if first => {
                        return Err(t!(
                            "노드 {node_id}에서 진행 중인 턴이 없습니다.",
                            node_id = node_id
                        ));
                    }
                    None => return Ok(()),
                }
            }
            first = false;
            if Instant::now() >= deadline {
                return Err(t!(
                    "노드 {node_id}의 에이전트가 {secs}초 안에 뜨지 않아 끝났는지 확인하지 못했습니다.",
                    node_id = node_id,
                    secs = SPAWN_WAIT.as_secs()
                ));
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        control
            .kill_tree()
            .map_err(|e| t!("에이전트 프로세스를 끝내지 못했습니다: {e}", e = e))
    }

    pub fn stop_all(&self) {
        self.closing.store(true, Ordering::SeqCst);
        let controls: Vec<Arc<dyn Control>> = self
            .runs()
            .values()
            .filter_map(|r| {
                r.stop.store(true, Ordering::SeqCst);
                r.control.clone()
            })
            .collect();
        for c in controls {
            if let Err(e) = c.kill_tree() {
                eprintln!(
                    "dndr daemon: {}",
                    t!(
                        "에이전트 프로세스(pid {pid})를 끝내지 못했다: {e}",
                        pid = c.pid(),
                        e = e
                    )
                );
            }
        }
    }

    pub fn wait_idle(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if self.runs().is_empty() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn watch_client(&self, node_id: i64, client_closed: &dyn Fn() -> bool, done: &AtomicBool) {
        loop {
            if done.load(Ordering::SeqCst) {
                return;
            }
            if client_closed() {
                break;
            }
            std::thread::sleep(CLIENT_POLL);
        }
        eprintln!(
            "dndr daemon: {}",
            t!(
                "노드 {node_id}에 send를 보낸 클라이언트가 끊겼다. 턴을 중단한다.",
                node_id = node_id
            )
        );
        if let Some(r) = self.runs().get_mut(&node_id) {
            r.closed = true;
        }
        crate::delegate::cascade(self, node_id, false);
        self.close_asks(
            node_id,
            t_in!(self.repo_lang(), "화면이 닫혀 거절했습니다."),
            "창이 닫힘",
        );
        let deadline = Instant::now() + SPAWN_WAIT;
        loop {
            if done.load(Ordering::SeqCst) {
                return;
            }
            match self.interrupt(node_id) {
                Ok(()) => break,
                Err(_) if Instant::now() < deadline => std::thread::sleep(CLIENT_POLL),
                Err(e) => {
                    eprintln!(
                        "dndr daemon: {}",
                        t!(
                            "노드 {node_id}에 중단을 보내지 못했다: {e}",
                            node_id = node_id,
                            e = e
                        )
                    );
                    break;
                }
            }
        }
        let deadline = Instant::now() + INTERRUPT_GRACE;
        while !done.load(Ordering::SeqCst) {
            if Instant::now() >= deadline {
                eprintln!(
                    "dndr daemon: {}",
                    t!(
                        "노드 {node_id}의 턴이 중단 뒤에도 끝나지 않아 프로세스를 끝낸다.",
                        node_id = node_id
                    )
                );
                if let Err(e) = self.stop(node_id) {
                    eprintln!(
                        "dndr daemon: {}",
                        t!(
                            "노드 {node_id}를 stop하지 못했다: {e}",
                            node_id = node_id,
                            e = e
                        )
                    );
                }
                return;
            }
            std::thread::sleep(CLIENT_POLL);
        }
    }

    pub fn watch_window(&self, node_id: i64, client_closed: &dyn Fn() -> bool, done: &AtomicBool) {
        loop {
            if done.load(Ordering::SeqCst) {
                return;
            }
            if client_closed() {
                break;
            }
            std::thread::sleep(CLIENT_POLL);
        }
        eprintln!(
            "dndr daemon: {}",
            t!(
                "노드 {node_id}에 보낸 창이 닫혔다. 턴은 끝까지 돈다.",
                node_id = node_id
            )
        );
        let why = dendra_core::lang::text(self.repo_lang(), LEFT_DENIED);
        let mut mine: Option<u64> = None;
        loop {
            {
                let mut runs = self.runs();
                match (runs.get_mut(&node_id), mine) {
                    (Some(r), None) => {
                        mine = Some(r.seq);
                        r.left = true;
                    }
                    (Some(r), Some(m)) if r.seq == m => r.left = true,
                    (Some(_), Some(_)) | (None, Some(_)) => return,
                    (None, None) => {}
                }
            }
            if mine.is_some() {
                self.close_asks(node_id, why, "창이 닫힘");
            }
            if done.load(Ordering::SeqCst) {
                return;
            }
            std::thread::sleep(CLIENT_POLL);
        }
    }

    fn running_control(&self, node_id: i64) -> Result<Arc<dyn Control>, String> {
        match self.runs().get(&node_id) {
            None => Err(t!(
                "노드 {node_id}에서 진행 중인 턴이 없습니다.",
                node_id = node_id
            )),
            Some(Run { control: None, .. }) => Err(t!(
                "노드 {node_id}의 에이전트를 아직 띄우는 중입니다. 잠시 뒤 다시 하십시오.",
                node_id = node_id
            )),
            Some(Run {
                control: Some(c), ..
            }) => Ok(Arc::clone(c)),
        }
    }

    #[cfg(test)]
    pub fn send(
        &self,
        node_id: i64,
        message: &str,
        options: &TurnOptions,
    ) -> Result<TurnReport, String> {
        self.send_with(node_id, message, options, &|_| {})
    }

    #[cfg(test)]
    pub fn send_with(
        &self,
        node_id: i64,
        message: &str,
        options: &TurnOptions,
        on: &dyn Fn(Progress),
    ) -> Result<TurnReport, String> {
        self.send_inner(node_id, message, options, &RunBy::person(), on, false)
            .map_err(|f| f.message)
    }

    pub fn send_asking(
        &self,
        node_id: i64,
        message: &str,
        options: &TurnOptions,
        on: &dyn Fn(Progress),
    ) -> Result<TurnReport, String> {
        self.send_inner(node_id, message, options, &RunBy::person(), on, true)
            .map_err(|f| f.message)
    }

    pub fn send_as(
        &self,
        node_id: i64,
        message: &str,
        options: &TurnOptions,
        by: &RunBy,
        on: &dyn Fn(Progress),
    ) -> Result<TurnReport, String> {
        self.send_inner(node_id, message, options, by, on, false)
            .map_err(|f| f.message)
    }

    pub(crate) fn send_watched(
        &self,
        node_id: i64,
        message: &str,
        options: &TurnOptions,
        by: &RunBy,
        on: &dyn Fn(Progress),
    ) -> Result<TurnReport, String> {
        self.send_inner(node_id, message, options, by, on, true)
            .map_err(|f| f.message)
    }

    pub(crate) fn send_job(
        &self,
        node_id: i64,
        message: &str,
        options: &TurnOptions,
        by: &RunBy,
    ) -> Result<TurnReport, SendFail> {
        self.send_inner(node_id, message, options, by, &|_| {}, false)
    }

    fn send_inner(
        &self,
        node_id: i64,
        message: &str,
        options: &TurnOptions,
        by: &RunBy,
        on: &dyn Fn(Progress),
        asks: bool,
    ) -> Result<TurnReport, SendFail> {
        if message.trim().is_empty() {
            return Err(String::from(t!("메시지가 비어 있습니다.")).into());
        }
        let mut plan = self.plan_open(node_id)?;

        let stop = Arc::new(AtomicBool::new(false));
        let mut unattended = by.cause != "person" || self.chain_unattended(&by.via);
        {
            let mut runs = self.runs();
            match runs.get(&node_id) {
                Some(r) if r.held.is_some() && r.held == by.slot => unattended |= r.unattended,
                Some(_) => return Err(busy(node_id).into()),
                None => {}
            }
            runs.insert(
                node_id,
                Run {
                    control: None,
                    tools: None,
                    stop: Arc::clone(&stop),
                    via: by.via.clone(),
                    unattended,
                    held: None,
                    card_actions: Vec::new(),
                    tree: by.tree,
                    closed: false,
                    review: None,
                    left: false,
                    refused: Vec::new(),
                    said: Default::default(),
                    seq: run_seq(),
                    asked: by.person_written().then(|| message.to_string()),
                },
            );
        }
        let _slot = RunSlot {
            sessions: self,
            node_id,
        };
        let _ = self.store().remove_setting(&left_key(node_id));
        if self.fold_undo(node_id) {
            plan = self.plan_open(node_id)?;
        }
        crate::board_sync::turn_started(node_id);
        let started = Instant::now();
        let requested_at = self.store().now()?;
        let cwd = plan.cwd.clone();
        let before = Later::start({
            let cwd = cwd.clone();
            move || GitSnapshot::take(Path::new(&cwd))
        });

        let (sent, notified) = crate::delegate::before_turn(self, node_id, message);
        let mut facts = Facts::default();
        let known = (by.person_written() && !unattended)
            .then(|| crate::used::snapshot(self, node_id))
            .flatten();
        let ask = Ask {
            message: &sent,
            options,
            on,
            auth: by.auth,
            unattended,
            asks,
            before: &before,
            starts_cards: by.cause == "person" && by.via.is_empty(),
            said: by.person_written().then_some(message),
        };
        let settled = match &options.data_only {
            Some(_) => Ok(None),
            None => self.settle_as(node_id, options, true),
        }
        .and_then(|c| {
            if c.is_some() {
                plan = self.plan_open(node_id)?;
            }
            Ok(c)
        });
        let settled = settled.and_then(|c| {
            if options.new_conversation && matches!(plan.open, Open::Resume { .. }) {
                let sid = new_session_id();
                self.store().set_native_session(node_id, &sid)?;
                plan.open = Open::Start { session_id: sid };
                plan.needs = None;
            } else if let Some(note) = self.fold_note(node_id, &plan, options, by, unattended)
                && let Open::Resume { session_id } = &plan.open
            {
                match self.fold_start(node_id, session_id) {
                    Ok(sid) => {
                        plan.open = Open::Start { session_id: sid };
                        plan.needs = None;
                        plan.folded = Some(note);
                    }
                    Err(e) => eprintln!("dndr daemon: {e}"),
                }
            }
            Ok(c)
        });
        let mut result = match &settled {
            Ok(_) => self.run_turn(node_id, &ask, plan, &stop, &mut facts),
            Err(e) => Err(e.clone()),
        };
        self.fold_undo(node_id);
        if let Ok(Some(c)) = &settled
            && let (Ok(r), Some(_)) = (&mut result, &c.instead)
        {
            r.notices.push(t!(
                "이 대화는 {agent}이(가) 합니다. {why}",
                agent = c.side.shown(),
                why = c.text()
            ));
        }
        if facts.turn_id.is_some() && !notified.is_empty() {
            match self.store().see_delegations(&notified, "turn") {
                Ok(seen) if !seen.is_empty() => {
                    if let Ok(r) = &mut result {
                        r.notices.push(crate::delegate::attached_notice(&seen));
                    }
                }
                Ok(_) => {}
                Err(e) => {
                    eprintln!(
                        "dndr daemon: {}",
                        t!(
                            "노드 {node_id}에 알린 맡긴 일을 적지 못했다: {e}",
                            node_id = node_id,
                            e = e
                        )
                    )
                }
            }
        }
        let denied = facts
            .end
            .as_ref()
            .map(|e| e.denied.clone())
            .unwrap_or_default();
        if !denied.is_empty()
            && !asks
            && let Ok(r) = &mut result
        {
            r.notices
                .push(crate::delegate::denied_notice(node_id, &denied));
        }
        let wall_ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);

        let after = before
            .get()
            .as_ref()
            .and_then(|_| GitSnapshot::take(Path::new(&cwd)));
        if let Some(note) = self.import_card(Path::new(&cwd))
            && let Ok(r) = &mut result
        {
            r.notices.push(note);
        }
        let git_files = match (before.get(), &after) {
            (Some(b), Some(a)) => b.changed(a),
            _ => None,
        };
        let git_checked = git_files.is_some();
        let files = touched::merge(
            Path::new(&cwd),
            &facts.edited_paths(),
            match &git_files {
                Some(f) if !facts.reads_only => f,
                _ => &[],
            },
        );
        let (outcome, is_error, mut result_text) = match (&facts.end, &result) {
            (Some(e), _) => (e.outcome.clone(), e.is_error, e.text.clone()),
            (None, Err(msg)) => ("not_started".to_string(), true, msg.clone()),
            (None, Ok(r)) => (r.outcome.clone(), r.is_error, r.text.clone()),
        };
        if let (Some(known), Some(turn), false, "completed") =
            (&known, facts.turn_id, is_error, outcome.as_str())
        {
            crate::used::record(self, node_id, turn, known, message, &result_text);
        }
        if by.person_written() && !is_error && outcome == "completed" {
            crate::split::after_person_turn(self, node_id, &result_text, !files.is_empty());
        }
        let up = if facts.turn_id.is_some() {
            let up = crate::delegate::at_turn_end(self, node_id, by);
            crate::delegate::drop_stale_continue(self, node_id);
            up
        } else {
            None
        };
        let review = self.runs().get(&node_id).and_then(|r| r.review.clone());
        let review = review_tail(&result_text, review);
        let up = match (review, up) {
            (Some(v), Some(u)) => Some(format!("{v}\n\n{u}")),
            (v, u) => v.or(u),
        };
        if let Some(up) = &up {
            if !result_text.is_empty() {
                result_text.push_str("\n\n");
            }
            result_text.push_str(up);
            if let Ok(r) = &mut result {
                if !r.text.is_empty() {
                    r.text.push_str("\n\n");
                }
                r.text.push_str(up);
            }
        }
        let end = facts.end.as_ref();
        let (card_actions, closed) = self
            .runs()
            .get(&node_id)
            .map(|r| (r.card_actions.clone(), r.closed))
            .unwrap_or_default();
        if closed {
            let why = t!(
                "보낸 창이 닫혀 Dendra가 이 턴을 멈췄습니다(에이전트는 사람이 화면을 보고 있을 때만 일합니다). 다시 보내면 \
                 이어서 합니다."
            );
            result_text = if result_text.trim().is_empty() {
                why.to_string()
            } else {
                format!("{why}\n\n{result_text}")
            };
        }
        let (kept_request, result_text) = match &options.data_only {
            Some(name) => (name.clone(), String::new()),
            None => (message.to_string(), result_text),
        };
        let entry = NewLedgerEntry {
            requested_at,
            request: kept_request,
            requester: self.requester_of(by),
            node_id,
            turn_id: facts.turn_id,
            session_id: facts.session_id.clone(),
            duration_ms: end.and_then(|e| e.duration_ms),
            wall_ms,
            usage: end.and_then(|e| e.usage),
            cost_usd: end.and_then(|e| e.cost_usd),
            cost_base_usd: facts.cost_base,
            cost_base_unread: facts.cost_unread,
            files,
            git_checked,
            outcome,
            is_error,
            result_text,
            run: LedgerRun {
                auth: facts.auth.as_ref().map(|a| a.kind.as_str().to_string()),
                auth_env: facts.auth.as_ref().and_then(|a| a.env.clone()),
                cause: by.cause.to_string(),
                cause_ref: by.cause_ref.clone(),
                model: facts.model.clone(),
            },
            card_actions,
        };
        if !entry.is_error
            && let (Some(v), Some(s)) = (&facts.notebook, &entry.session_id)
        {
            let _ = self
                .store()
                .set_setting(&notebook_key(node_id), &format!("{s}:{v}"));
        }
        if !entry.is_error
            && let Some(v) = &facts.rules
        {
            let _ = self.store().set_setting(&rules_key(node_id), v);
        }
        if !entry.is_error
            && let Some(v) = &facts.guide
        {
            let _ = self.store().set_setting(&guide_key(node_id), v);
        }
        let recorded = self.store().add_ledger(&entry);
        let refused = self
            .runs()
            .get(&node_id)
            .map(|r| r.refused.clone())
            .unwrap_or_default();
        if let Ok(id) = &recorded
            && !refused.is_empty()
        {
            let kept = serde_json::json!({ "ledger": id, "tools": refused }).to_string();
            if let Err(e) = self.store().set_setting(&left_key(node_id), &kept) {
                eprintln!("dndr daemon: {e}");
            }
        }
        if let Err(e) = &recorded {
            eprintln!(
                "dndr daemon: {}",
                t!(
                    "노드 {node_id}의 send를 작업 대장에 적지 못했다: {e}",
                    node_id = node_id,
                    e = e
                )
            );
        }
        if let Some(d) = by.tree.and_then(|t| t.delegation)
            && let Err(e) = self.store().end_delegation(
                d,
                recorded.as_ref().ok().copied(),
                &denied,
                up.as_deref(),
            )
        {
            eprintln!(
                "dndr daemon: {}",
                t!(
                    "노드 {node_id}의 맡긴 일 {d}이 끝난 것을 적지 못했다: {e}",
                    node_id = node_id,
                    d = d,
                    e = e
                )
            );
        }
        slow_finish(node_id, &facts);
        match (result, recorded) {
            (Ok(mut r), Ok(id)) => {
                r.ledger_id = Some(id);
                Ok(r)
            }
            (Ok(mut r), Err(e)) => {
                r.notices.push(e);
                Ok(r)
            }
            (Err(message), Ok(_)) => Err(SendFail {
                message,
                recorded: true,
            }),
            (Err(msg), Err(e)) => Err(t!("{msg}\n알림: {e}", msg = msg, e = e).into()),
        }
    }

    fn run_turn(
        &self,
        node_id: i64,
        ask: &Ask<'_>,
        plan: Plan,
        stop: &AtomicBool,
        facts: &mut Facts,
    ) -> Result<TurnReport, String> {
        let Ask {
            message,
            options,
            on,
            auth,
            unattended,
            asks,
            before,
            starts_cards,
            said,
        } = *ask;
        let Plan {
            provider,
            open,
            cwd,
            needs,
            folded,
        } = plan;
        let adapter = self
            .adapter_of(&provider)
            .ok_or_else(|| unsupported(node_id, &provider))?;
        let mut session_id = open.session_id().to_string();
        facts.session_id = Some(session_id.clone());
        let mut notices: Vec<String> = Vec::new();

        if let Some((sid, dir)) = &needs {
            match self.backup.ensure(adapter, sid, Path::new(dir)) {
                Ok(Ensured::Present | Ensured::Unsupported) => {}
                Ok(Ensured::Restored(p)) => notices.push(t!(
                    "세션 {sid}의 대화 기록 원본이 없어 Dendra 사본을 되돌렸습니다: {path}",
                    sid = sid,
                    path = p.display()
                )),
                Ok(Ensured::Missing) => notices.push(t!(
                    "세션 {sid}의 대화 기록이 원본도 Dendra 사본도 없습니다.",
                    sid = sid
                )),
                Err(e) => notices.push(e),
            }
        }
        let carried = match &needs {
            None => Some(0.0),
            Some((sid, dir)) => match adapter.carried_cost(sid, Path::new(dir)) {
                Ok(c) => Some(c),
                Err(e) => {
                    notices.push(t!(
                        "앞선 세션 비용을 읽지 못해 이 턴의 비용을 세션 누계 그대로 적습니다(더 셀 수 있음): {e}",
                        e = e
                    ));
                    None
                }
            },
        };
        let with_notices = |mut msg: String, notices: &[String]| {
            for n in notices {
                msg.push_str(&t!("\n알림: {n}", n = n));
            }
            msg
        };

        let (profile, profile_notes, notebook, rules, guide) = self
            .profile(
                &provider,
                node_id,
                Path::new(&cwd),
                unattended,
                asks,
                said,
                matches!(open, Open::Start { .. }),
                options.tools.as_deref() == Some(""),
            )
            .map_err(|e| with_notices(e, &notices))?;
        let empty = options.data_only.is_some() || options.bare.is_some();
        let mut profile = if empty {
            data_only_profile(profile)
        } else {
            profile
        };
        let _bare = match &options.bare {
            Some(text) => {
                let (file, hold) = self
                    .data_dir()
                    .ok_or_else(|| t!("데이터 폴더를 모름").to_string())
                    .and_then(|d| dendra_core::personal::compose::bare_prompt(d, text))
                    .map_err(|e| with_notices(e, &notices))?;
                profile.append_prompt_file = Some(file);
                Some(hold)
            }
            None => None,
        };
        notices.extend(profile_notes);
        facts.reads_only = profile.codex.is_some() && turn_tools(&profile, options).is_none();
        let mut fold_pending = folded.is_some();
        if let Some(fold) = folded {
            profile.turn_note = Some(match profile.turn_note.take() {
                Some(n) => format!("{fold}\n{n}"),
                None => fold,
            });
        }
        if !empty
            && let Some(n) = said.and_then(|m| crate::curator::check::spots_note(self, node_id, m))
        {
            profile.turn_note = Some(match profile.turn_note.take() {
                Some(old) => format!("{old}\n{n}"),
                None => n,
            });
        }
        if !empty {
            facts.notebook = notebook;
            facts.rules = rules;
            facts.guide = guide;
        }
        let mut worktree_gate = match &self.data {
            Some(data) => dendra_core::isolate::WorktreeGate::global()
                .enter_cwd(data, Path::new(&cwd), gate_turn(&profile))
                .map_err(|e| with_notices(e, &notices))?,
            None => None,
        };
        let auth = adapter
            .auth(auth, &env_present)
            .map_err(|e| with_notices(e, &notices))?;
        facts.auth = Some(auth.clone());
        if unattended && auth.kind == AuthKind::Login {
            return Err(with_notices(
                crate::unattended::login_waits().to_string(),
                &notices,
            ));
        }
        before.get();
        let opened = adapter
            .open(&OpenRequest {
                cwd: Path::new(&cwd),
                open: open.clone(),
                options,
                profile: &profile,
                auth: &auth,
                ask_permission: asks || !(unattended || empty || options.no_prompts),
                drafts: asks && options.data_only.is_none(),
            })
            .map_err(|e| with_notices(e, &notices))?;
        if starts_cards {
            let moved = crate::cards::start_on_send(self, node_id);
            if !moved.is_empty() {
                on(Progress::Notices(moved.clone()));
            }
            notices.splice(0..0, moved);
        }
        let control = opened.control;
        let mut events = opened.events;
        if let Some(run) = self.runs().get_mut(&node_id) {
            run.tools = turn_tools(&profile, options);
            run.control = Some(Arc::clone(&control));
        }
        if stop.load(Ordering::SeqCst) {
            if control.kill_tree().is_err() && keep_gate(&mut worktree_gate) {
                notices.push(gate_kept_note().to_string());
            }
            return Err(with_notices(
                t!("에이전트를 띄우는 중에 stop 요청을 받아 끝냈습니다. 메시지는 보내지 않았습니다.")
                    .into(),
                &notices,
            ));
        }

        let always = crate::always::may_offer(asks, starts_cards, unattended, profile.low)
            .then(|| crate::always::service_of(self, node_id, Path::new(&cwd)))
            .flatten();

        let mut turn_id: Option<i64> = None;
        let mut uuids: Vec<String> = Vec::new();
        let mut end: Option<TurnEnd> = None;
        let mut failure: Option<String> = None;
        let mut draft = Draft::default();

        if let Err(e) = control.send(message) {
            failure = Some(t!("메시지를 보낼 수 없습니다: {e}", e = e));
        } else {
            loop {
                let ev = match events.next_event() {
                    Ok(Some(ev)) => ev,
                    Ok(None) => break,
                    Err(e) => {
                        failure = Some(t!("에이전트 출력을 읽을 수 없습니다: {e}", e = e));
                        break;
                    }
                };
                let step: Result<bool, String> = (|| match ev {
                    Event::Init { session_id: got } => {
                        if adapter.fixes_session_id() && got != session_id {
                            return Err(t!(
                                "에이전트가 다른 세션 ID를 썼습니다: 기대 {session_id}, 실제 {got}",
                                session_id = session_id,
                                got = got
                            ));
                        }
                        if got != session_id {
                            if matches!(open, Open::Resume { .. }) {
                                return Err(t!(
                                    "에이전트가 다른 세션 ID를 썼습니다: 기대 {session_id}, 실제 {got}",
                                    session_id = session_id,
                                    got = got
                                ));
                            }
                            self.store().set_native_session(node_id, &got)?;
                            facts.session_id = Some(got.clone());
                            session_id = got;
                        }
                        self.ensure_turn(node_id, &mut turn_id)?;
                        on(Progress::Started);
                        Ok(false)
                    }
                    Event::Assistant {
                        uuid,
                        text,
                        edits,
                        parts,
                        model,
                    } => {
                        draft = Draft::default();
                        if model.is_some() {
                            facts.model = model;
                        }
                        let t = self.ensure_turn(node_id, &mut turn_id)?;
                        let kept = match &options.data_only {
                            Some(name) => name.clone(),
                            None => preview(&text),
                        };
                        self.store().add_assistant_message(t, &uuid, &kept)?;
                        let (said, steps) = said_and_steps(&parts, Path::new(&cwd));
                        on(Progress::Assistant {
                            text: said,
                            tools: edits.len(),
                            steps,
                        });
                        facts.said_at = Some(Instant::now());
                        uuids.push(uuid);
                        facts.edits.extend(edits);
                        Ok(false)
                    }
                    Event::Draft { text, new } => {
                        if let Some(text) = draft.add(&text, new, Instant::now()) {
                            on(Progress::Draft(text));
                        }
                        Ok(false)
                    }
                    Event::ToolResults(results) => {
                        for r in &results {
                            on(Progress::ToolDone {
                                id: r.tool_use_id.clone(),
                                ok: !r.is_error,
                            });
                        }
                        facts.ok_tools.extend(
                            results
                                .into_iter()
                                .filter(|r| !r.is_error)
                                .map(|r| r.tool_use_id),
                        );
                        Ok(false)
                    }
                    Event::TurnEnd(e) => {
                        self.ensure_turn(node_id, &mut turn_id)?;
                        end = Some(e);
                        facts.ended_at = Some(Instant::now());
                        on(Progress::Finishing);
                        Ok(true)
                    }
                    Event::Permission(p) => {
                        let written = facts.edited_paths();
                        let place = (Path::new(&cwd), always.as_deref(), &written[..]);
                        self.ask_person(node_id, &control, p, asks, place, on);
                        Ok(false)
                    }
                    Event::Limit(info) => {
                        if let Some(a) = &facts.auth {
                            self.limits.record(
                                adapter.provider(),
                                a.kind,
                                info,
                                crate::limits::now(),
                            );
                        }
                        Ok(false)
                    }
                    Event::Other { .. } => Ok(false),
                })();
                if fold_pending && turn_id.is_some() {
                    self.fold_done(node_id);
                    fold_pending = false;
                }
                match step {
                    Ok(false) => {}
                    Ok(true) => break,
                    Err(e) => {
                        failure = Some(e);
                        break;
                    }
                }
            }
        }

        self.close_asks(
            node_id,
            t_in!(self.repo_lang(), "턴이 끝나 거절했습니다."),
            "턴이 끝남",
        );
        control.close_input();
        control.wait_exit(EXIT_GRACE);
        let cleanup = control.kill_tree();
        facts.down_at = Some(Instant::now());
        let gate_kept = cleanup.is_err() && keep_gate(&mut worktree_gate);
        if gate_kept {
            notices.push(gate_kept_note().to_string());
        }
        let stopped = stop.load(Ordering::SeqCst);

        let Some(turn_id) = turn_id else {
            let tail = control.stderr_tail();
            let mut msg = String::from(t!("에이전트가 턴을 시작하지 않고 끝났습니다."));
            if stopped {
                msg = t!("stop 요청으로 턴이 시작되기 전에 끝냈습니다.").into();
            }
            if let Some(f) = failure {
                msg.push_str(&format!(" {f}"));
            }
            if matches!(&open, Open::Fork { at: Some(_), .. }) && tail.contains("resume-session-at")
            {
                msg.push_str(t!(
                    " 이 Claude Code 판이 대화를 중간 지점에서 이어 가는 옵션(--resume-session-at)을 받지 않았을 수 있습니다."
                ));
            }
            if !tail.trim().is_empty() {
                msg.push_str(&t!("\n에이전트 표준 오류:\n{tail}", tail = tail.trim_end()));
            }
            return Err(with_notices(msg, &notices));
        };
        facts.turn_id = Some(turn_id);

        let copied = match options.data_only {
            Some(_) => Ok(Saved::Unsupported),
            None => self.backup.save(adapter, &session_id, Path::new(&cwd)),
        };
        match copied {
            Ok(Saved::Copied(_) | Saved::Unsupported) => {}
            Ok(Saved::NoOriginal) => notices.push(t!(
                "세션 {session_id}의 대화 기록 원본을 찾지 못해 사본을 만들지 못했습니다.",
                session_id = session_id
            )),
            Err(e) => notices.push(e),
        }

        let mut report_end = match end {
            Some(mut e) if e.is_error && self.closing.load(Ordering::SeqCst) => {
                e.outcome = "daemon_stopped".into();
                e
            }
            Some(e) => e,
            None => TurnEnd {
                outcome: if self.closing.load(Ordering::SeqCst) {
                    "daemon_stopped"
                } else if stopped {
                    "stopped"
                } else {
                    "exited"
                }
                .into(),
                subtype: String::new(),
                is_error: true,
                text: failure.clone().unwrap_or_default(),
                cost_usd: None,
                duration_ms: None,
                usage: None,
                denied: Vec::new(),
            },
        };
        let (cost, base) = dendra_core::adapter::turn_cost(report_end.cost_usd, carried);
        facts.cost_unread = cost.is_some() && carried.is_none();
        report_end.cost_usd = cost;
        facts.cost_base = base;
        facts.end = Some(report_end.clone());
        self.store().end_turn(
            turn_id,
            &TurnRecord {
                outcome: report_end.outcome.clone(),
                is_error: report_end.is_error,
                cost_usd: report_end.cost_usd,
                duration_ms: report_end.duration_ms,
            },
        )?;
        if let Err(e) = cleanup {
            let mut msg = t!(
                "턴은 끝났지만(결과: {outcome}) 에이전트 프로세스를 모두 끝내지 못했습니다: {e}",
                outcome = report_end.outcome,
                e = e
            );
            if gate_kept {
                msg.push(' ');
                msg.push_str(gate_kept_note());
            }
            return Err(msg);
        }
        let ok = !report_end.is_error && !stopped && options.data_only.is_none();
        notices.extend(crate::done_mark::apply(self, node_id, &report_end.text, ok));
        if asks && starts_cards && !report_end.is_error {
            notices.extend(crate::cards::closing_notes(self, node_id, &report_end.text));
        }
        Ok(TurnReport {
            node_id,
            turn_id,
            session_id,
            outcome: report_end.outcome,
            is_error: report_end.is_error,
            text: report_end.text,
            cost_usd: report_end.cost_usd,
            duration_ms: report_end.duration_ms,
            assistant_uuids: uuids,
            pid: control.pid(),
            notices,
            ledger_id: None,
        })
    }

    fn plan_open(&self, node_id: i64) -> Result<Plan, String> {
        let st = self.store();
        let node = st
            .get_node(node_id)?
            .ok_or_else(|| t!("노드 {n}이 없습니다.", n = node_id))?;
        let (Some(provider), Some(sid), Some(cwd)) =
            (&node.provider, &node.native_session_id, &node.cwd)
        else {
            return Err(t!(
                "노드 {node_id}에는 세션이 없습니다. `dndr session start {node_id} --cwd <폴더>`를 먼저 하십시오.",
                node_id = node_id
            ));
        };
        let adapter = self
            .adapter_of(provider)
            .ok_or_else(|| unsupported(node_id, provider))?;
        let mut needs = None;
        let open = if st.session_started(node_id)? {
            needs = Some((sid.clone(), cwd.clone()));
            Open::Resume {
                session_id: sid.clone(),
            }
        } else if let Some(point) = &node.fork_point {
            let parent_id = node.parent_id.ok_or_else(|| {
                t!(
                    "fork한 노드 {node_id}에 부모가 없습니다.",
                    node_id = node_id
                )
            })?;
            let parent = st
                .get_node(parent_id)?
                .ok_or_else(|| t!("부모 노드 {parent_id}이 없습니다.", parent_id = parent_id))?;
            let from = fold::fork_source(&st, parent_id, point)
                .or(parent.native_session_id)
                .ok_or_else(|| {
                    t!(
                        "부모 노드 {parent_id}에 세션이 없습니다.",
                        parent_id = parent_id
                    )
                })?;
            needs = Some((from.clone(), parent.cwd.unwrap_or_else(|| cwd.clone())));
            let at = if adapter.forks_midway() {
                Some(point.clone())
            } else {
                let last = st.turns(parent_id)?.last().map(|t| t.id);
                let end = st.assistant_messages(parent_id)?.pop();
                let at_end = end.is_some_and(|m| m.uuid == *point && Some(m.turn_id) == last);
                if !at_end || self.runs().contains_key(&parent_id) {
                    return Err(t!(
                        "이 에이전트({provider})는 대화를 끝에서만 나눌 수 있습니다. 노드 {parent_id}의 대화가 나눈 자리보다 \
                         더 나아갔거나 지금 돌고 있습니다. 끝난 뒤 새로 나누십시오.",
                        provider = provider,
                        parent_id = parent_id
                    ));
                }
                None
            };
            Open::Fork {
                from_session_id: from,
                session_id: sid.clone(),
                at,
            }
        } else {
            Open::Start {
                session_id: sid.clone(),
            }
        };
        Ok(Plan {
            folded: None,
            provider: provider.clone(),
            open,
            cwd: cwd.clone(),
            needs,
        })
    }

    pub(crate) fn ask_person(
        &self,
        node_id: i64,
        control: &Arc<dyn Control>,
        p: PermissionAsk,
        asks: bool,
        (cwd, always, written): (&Path, Option<&str>, &[String]),
        on: &dyn Fn(Progress),
    ) {
        let mut asked = words::asked(
            &p.request_id,
            p.tool_use_id.as_deref(),
            &p.tool,
            &p.input,
            cwd,
            self.ask_wait.as_secs(),
        );
        let rl = self.repo_lang();
        let refuse = |message: &str, why: &str| {
            crate::split::refused(node_id);
            let _ = control.answer_permission(
                &p.request_id,
                &PermissionAnswer::Deny {
                    message: message.into(),
                },
            );
            record_answer(
                self.data.as_deref(),
                node_id,
                &p.tool,
                &asked,
                false,
                why,
                "Dendra",
            );
        };
        let top = crate::allow::top_write(self, &p.tool, &p.input, cwd, rl);
        let at_top = asks && top != crate::allow::Auto::Ask;
        let auto = if at_top {
            top
        } else {
            crate::allow::auto_read(self, node_id, &p.tool, &p.input, cwd, rl)
        };
        if let crate::allow::Auto::Refuse(message) = &auto {
            let _ = control.answer_permission(
                &p.request_id,
                &PermissionAnswer::Deny {
                    message: message.clone(),
                },
            );
            record_answer(
                self.data.as_deref(),
                node_id,
                &p.tool,
                &asked,
                false,
                if at_top {
                    "회사 폴더 맨 위의 새 파일"
                } else {
                    "데이터 폴더를 품은 찾기"
                },
                "Dendra",
            );
            return;
        }
        if auto == crate::allow::Auto::Allow {
            let sent = control.answer_permission(
                &p.request_id,
                &PermissionAnswer::Allow {
                    input: p.input.clone(),
                },
            );
            record_answer(
                self.data.as_deref(),
                node_id,
                &p.tool,
                &asked,
                sent.is_ok(),
                if at_top {
                    "회사 폴더 맨 위의 있던 파일"
                } else {
                    "회사 파일 읽기"
                },
                "Dendra",
            );
            return;
        }
        if !asks {
            refuse(
                t_in!(rl, "답할 사람이 없어 거절했습니다."),
                "답할 사람이 없음",
            );
            return;
        }
        if always.is_some() && crate::look::only_looks(self, node_id, &p.tool, &p.input, cwd) {
            let sent = control.answer_permission(
                &p.request_id,
                &PermissionAnswer::Allow {
                    input: p.input.clone(),
                },
            );
            record_answer(
                self.data.as_deref(),
                node_id,
                &p.tool,
                &asked,
                sent.is_ok(),
                "보기만 하는 명령",
                "Dendra",
            );
            return;
        }
        let offer = always.and_then(|service| {
            let command = crate::always::simple(&p.tool, &p.input)
                .or_else(|| crate::look::runs_one(self, node_id, &p.tool, &p.input, cwd))?;
            Some((service.to_string(), p.tool.clone(), command))
        });
        if let Some((service, tool, command)) = &offer
            && crate::always::allowed(&self.store(), service, tool, command)
        {
            let sent = control.answer_permission(
                &p.request_id,
                &PermissionAnswer::Allow {
                    input: p.input.clone(),
                },
            );
            record_answer(
                self.data.as_deref(),
                node_id,
                &p.tool,
                &asked,
                sent.is_ok(),
                "앞으로 묻지 않기로 한 명령",
                "Dendra",
            );
            return;
        }
        let said = self
            .runs()
            .get(&node_id)
            .map(|r| r.said.clone())
            .unwrap_or_default();
        let covered =
            always.is_some() && !asked.detail_cut && crate::always::this_turn(&p.tool, &p.input);
        if covered && said.rest(&p.tool, &p.input) {
            let sent = control.answer_permission(
                &p.request_id,
                &PermissionAnswer::Allow {
                    input: p.input.clone(),
                },
            );
            record_answer(
                self.data.as_deref(),
                node_id,
                &p.tool,
                &asked,
                sent.is_ok(),
                "이 답에서는 그만 묻기로 한 명령",
                "Dendra",
            );
            return;
        }
        if self.runs().get(&node_id).is_some_and(|r| r.left) {
            self.count_left(node_id, std::slice::from_ref(&p.tool));
            refuse(dendra_core::lang::text(rl, LEFT_DENIED), "창이 닫힘");
            return;
        }
        asked.always = offer.is_some();
        asked.always_what = offer.as_ref().map(|o| o.2.clone());
        asked.rest = covered && said.tired();
        let rest = asked.rest;
        let seen = crate::script_peek::peek(self, node_id, &p.tool, &p.input, cwd, written);
        asked.scripts = seen.iter().map(|s| s.script.clone()).collect();
        let id = p.request_id.clone();
        let (wake, woken) = std::sync::mpsc::channel::<()>();
        lock(&self.asks).insert(
            id.clone(),
            Pending {
                node_id,
                control: Arc::clone(control),
                input: p.input,
                tool: p.tool,
                asked: asked.clone(),
                offer,
                rest,
                scripts: seen,
                _wake: wake,
            },
        );
        if self.runs().get(&node_id).is_some_and(|r| r.left) {
            self.close_asks(
                node_id,
                dendra_core::lang::text(rl, LEFT_DENIED),
                "창이 닫힘",
            );
            return;
        }
        on(Progress::Permission(Box::new(asked)));
        let table = Arc::clone(&self.asks);
        let data = self.data.clone();
        let wait = self.ask_wait;
        let threads = Arc::clone(&self.ask_threads);
        threads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let spawned = std::thread::Builder::new()
            .name("permission-wait".into())
            .spawn(move || {
                struct Count(Arc<std::sync::atomic::AtomicUsize>);
                impl Drop for Count {
                    fn drop(&mut self) {
                        self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                    }
                }
                let _count = Count(threads);
                if !matches!(
                    woken.recv_timeout(wait),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                ) {
                    return;
                }
                let Some(p) = lock(&table).remove(&id) else {
                    return;
                };
                crate::split::refused(p.node_id);
                let _ = p.control.answer_permission(
                    &id,
                    &PermissionAnswer::Deny {
                        message: t_in!(
                            rl,
                            "사람이 {mins}분 안에 답하지 않아 거절했습니다. 이 동작은 하지 않았습니다. 답의 맨 앞에 \
                             허락이 없어 하지 못한 일을 분명히 적고, 사람이 다시 시키면 이어서 할 수 있다고 말하십시오. \
                             막힌 동작을 다른 길로 돌아 하지 않습니다.",
                            mins = wait.as_secs().div_ceil(60)
                        ),
                    },
                );
                record_answer(
                    data.as_deref(),
                    p.node_id,
                    &p.tool,
                    &p.asked,
                    false,
                    "답이 없음",
                    "Dendra",
                );
            });
        if spawned.is_err() {
            self.ask_threads
                .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    pub fn answer_permission(
        &self,
        node_id: i64,
        request_id: &str,
        allow: bool,
        keep: impl Into<crate::always::Keep>,
    ) -> Result<bool, String> {
        use crate::always::Keep;
        let p = {
            let mut t = lock(&self.asks);
            match t.get(request_id) {
                Some(p) if p.node_id == node_id => t.remove(request_id),
                _ => None,
            }
        }
        .ok_or(t!("이미 답했거나 끝난 허락 요청입니다."))?;
        let answer = if allow {
            PermissionAnswer::Allow {
                input: p.input.clone(),
            }
        } else {
            PermissionAnswer::Deny {
                message: t_in!(
                    self.repo_lang(),
                    "사람이 화면에서 거절했습니다. 이 동작은 하지 마십시오."
                )
                .into(),
            }
        };
        if !allow {
            crate::split::refused(node_id);
        }
        let keep = match keep.into() {
            Keep::Rest if !p.rest => Keep::Once,
            Keep::Always if p.offer.is_none() => Keep::Once,
            k => k,
        };
        if let Some(r) = self.runs().get_mut(&node_id) {
            r.said.answer(allow, keep, &p.tool, &p.input);
        }
        let sent = p.control.answer_permission(request_id, &answer);
        let allowed = allow && sent.is_ok();
        let mut kept = Ok(());
        let mut why = "사람이 누름";
        if let Some((service, tool, command)) =
            p.offer.as_ref().filter(|_| allowed && keep == Keep::Always)
        {
            kept = crate::always::add(&self.store(), service, tool, command);
            why = "사람이 누름(앞으로 묻지 않기)";
        } else if keep == Keep::Rest {
            why = "사람이 누름(이 답에서는 그만 묻기)";
        }
        record_answer(
            self.data.as_deref(),
            node_id,
            &p.tool,
            &p.asked,
            allowed,
            why,
            &os_user(),
        );
        sent.map_err(|e| t!("에이전트에 답을 보내지 못했습니다: {e}", e = e))?;
        kept.map_err(|e| {
            t!(
                "이번에는 허락했지만 앞으로 묻지 않기는 저장하지 못했습니다: {e}",
                e = e
            )
        })?;
        Ok(allowed)
    }

    pub fn script_changed(
        &self,
        node_id: i64,
        request_id: &str,
    ) -> Option<Vec<crate::script_peek::Script>> {
        let mut asks = lock(&self.asks);
        let p = asks.get_mut(request_id).filter(|p| p.node_id == node_id)?;
        if !crate::script_peek::changed(&mut p.scripts) {
            return None;
        }
        p.asked.scripts = p.scripts.iter().map(|s| s.script.clone()).collect();
        Some(p.asked.scripts.clone())
    }

    fn close_asks(&self, node_id: i64, message: &str, why: &str) {
        let left: Vec<(String, Pending)> = {
            let mut t = lock(&self.asks);
            let ids: Vec<String> = t
                .iter()
                .filter(|(_, p)| p.node_id == node_id)
                .map(|(k, _)| k.clone())
                .collect();
            ids.into_iter()
                .filter_map(|k| t.remove(&k).map(|p| (k, p)))
                .collect()
        };
        if why == "창이 닫힘" {
            let tools: Vec<String> = left.iter().map(|(_, p)| p.tool.clone()).collect();
            self.count_left(node_id, &tools);
        }
        for (id, p) in left {
            let _ = p.control.answer_permission(
                &id,
                &PermissionAnswer::Deny {
                    message: message.into(),
                },
            );
            record_answer(
                self.data.as_deref(),
                node_id,
                &p.tool,
                &p.asked,
                false,
                why,
                "Dendra",
            );
        }
    }

    fn count_left(&self, node_id: i64, tools: &[String]) {
        if let Some(r) = self.runs().get_mut(&node_id)
            && r.left
            && !r.unattended
        {
            r.refused.extend_from_slice(tools);
        }
    }

    pub fn left_undone(&self, node_id: i64) -> Option<(i64, Vec<String>)> {
        let kept = self.store().setting(&left_key(node_id)).ok()??;
        let v: serde_json::Value = serde_json::from_str(&kept).ok()?;
        let tools = serde_json::from_value(v.get("tools")?.clone()).ok()?;
        Some((v.get("ledger")?.as_i64()?, tools))
    }

    fn ensure_turn(&self, node_id: i64, turn_id: &mut Option<i64>) -> Result<i64, String> {
        if let Some(t) = *turn_id {
            return Ok(t);
        }
        let t = self.store().begin_turn(node_id)?;
        *turn_id = Some(t);
        Ok(t)
    }
}

pub(crate) fn os_user() -> String {
    dendra_core::proc::user_name().unwrap_or_else(|| "알 수 없음".to_string())
}

struct RunSlot<'a> {
    sessions: &'a Sessions,
    node_id: i64,
}

impl Drop for RunSlot<'_> {
    fn drop(&mut self) {
        {
            let mut runs = self.sessions.runs();
            runs.remove(&self.node_id);
            self.sessions.ended.bump();
        }
        if !std::thread::panicking() {
            crate::delegate::after_release(self.sessions, self.node_id);
            self.sessions.retry_revoke();
            crate::board_sync::turn_ended(self.sessions, self.node_id);
        }
    }
}

fn gate_kept_note() -> &'static str {
    t!(
        "에이전트 프로세스가 다 끝나지 않아 이 카드 작업 폴더의 막음을 풀지 않습니다. Dendra를 다시 시작할 때까지 이 작업 폴더에서는 \
         다른 수준의 세션(낮은 무결성 수준의 작업 세션이나 보통 수준의 검토 세션)을 띄우지 않습니다."
    )
}

pub(crate) fn gate_turn(p: &dendra_core::adapter::SessionProfile) -> dendra_core::isolate::Turn {
    use dendra_core::isolate::Turn;
    match &p.codex {
        Some(c) => Turn::Codex { writes: c.works() },
        None if p.low => Turn::Low,
        None if p.no_project && !p.off_card => Turn::Closed,
        None => Turn::Open,
    }
}

fn turn_tools(
    p: &dendra_core::adapter::SessionProfile,
    options: &TurnOptions,
) -> Option<dendra_core::proto::TurnTools> {
    let plan = dendra_core::adapter::codex::narrow(p.codex.as_ref()?, options).ok()?;
    let low = plan.low.clone()?;
    plan.works().then_some(dendra_core::proto::TurnTools {
        write: plan.write,
        run: plan.run,
        cwd: low.cwd,
        tmp: low.tmp,
    })
}

fn keep_gate(g: &mut Option<dendra_core::isolate::WorktreeGuard>) -> bool {
    match g.take() {
        Some(guard) => {
            guard.keep();
            true
        }
        None => false,
    }
}

const SLOW_FINISH: Duration = Duration::from_secs(3);

fn slow_finish(node_id: i64, f: &Facts) {
    let Some(from) = f.said_at.or(f.ended_at) else {
        return;
    };
    let total = from.elapsed();
    if total < SLOW_FINISH {
        return;
    }
    let ms = |a: Option<Instant>, b: Option<Instant>| match (a, b) {
        (Some(a), Some(b)) => b.saturating_duration_since(a).as_millis().to_string(),
        _ => "-".into(),
    };
    let now = Some(Instant::now());
    eprintln!(
        "dndr daemon: {}",
        t!(
            "노드 {node_id}의 턴 끝 처리가 {total}ms 걸렸다(답→결과 {a}ms, 결과→프로세스 내림 {b}ms, 내림→끝 {c}ms).",
            node_id = node_id,
            total = total.as_millis(),
            a = ms(f.said_at, f.ended_at),
            b = ms(f.ended_at, f.down_at),
            c = ms(f.down_at, now)
        )
    );
}

const DRAFT_EVERY: Duration = Duration::from_millis(100);

#[derive(Default)]
struct Draft {
    text: String,
    sent: Option<Instant>,
}

impl Draft {
    fn add(&mut self, piece: &str, new: bool, now: Instant) -> Option<String> {
        if new {
            self.text.clear();
        }
        self.text.push_str(piece);
        if self
            .sent
            .is_some_and(|t| now.duration_since(t) < DRAFT_EVERY)
        {
            return None;
        }
        let shown = draft_shown(&self.text);
        (!shown.trim().is_empty()).then(|| {
            self.sent = Some(now);
            shown
        })
    }
}

fn draft_shown(text: &str) -> String {
    let mut t = text;
    for (open, close) in [("<!--", "-->"), ("```dendra-", "\n```")] {
        if let Some(at) = t.rfind(open)
            && !t[at + open.len()..].contains(close)
        {
            t = &t[..at];
        }
    }
    for part in ["<!-", "<!", "<"] {
        t = t.strip_suffix(part).unwrap_or(t);
    }
    let last = t.rfind('\n').map_or(0, |i| i + 1);
    let line = &t[last..];
    if ["\\", ":/", "~", ".claude"]
        .iter()
        .any(|m| line.contains(m))
        || line.starts_with("```")
    {
        t = &t[..last];
    }
    dendra_core::paths::without_claude_paths(t)
}

fn said_and_steps(parts: &[Part], cwd: &Path) -> (String, Vec<words::Step>) {
    let mut said: Vec<&str> = Vec::new();
    let mut steps = Vec::new();
    for p in parts {
        match p {
            Part::Text(t) if !t.trim().is_empty() => said.push(t),
            Part::Tool { id, name, input } => steps.push(words::step(id, name, input, cwd)),
            _ => {}
        }
    }
    (said.join("\n\n"), steps)
}

const NOTEBOOK_AGAIN: u32 = 10;

type Profiled = (
    SessionProfile,
    Vec<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct GuideSeen {
    s: String,
    base: String,
    told: String,
    quiet: u32,
}

fn guide_key(node_id: i64) -> String {
    format!("guide_seen:{node_id}")
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct RulesSeen {
    s: String,
    base: dendra_core::personal::rules_note::Versions,
    told: dendra_core::personal::rules_note::Versions,
    quiet: u32,
    #[serde(default)]
    k: bool,
}

#[derive(Default)]
struct Asked {
    job: dendra_core::personal::pick::Query,
    message: dendra_core::personal::pick::Query,
}

fn rules_key(node_id: i64) -> String {
    format!("rules_seen:{node_id}")
}

fn pickable(
    data: &Path,
    repo: &Path,
    cwd: &Path,
    scope: &dendra_core::personal::rules_note::Scope,
) -> std::collections::HashSet<String> {
    use dendra_core::personal::{index, rules_note};
    let cwd_is_repo = dendra_core::paths::final_path(cwd)
        .ok()
        .zip(dendra_core::paths::final_path(repo).ok())
        .is_some_and(|(a, b)| a == b);
    let Ok((rules, _)) = rules_note::session_rules(data, repo, scope, cwd_is_repo) else {
        return Default::default();
    };
    index::split_rules(rules)
        .1
        .into_iter()
        .map(|r| r.path)
        .collect()
}

fn left_key(node_id: i64) -> String {
    format!("left_undone:{node_id}")
}

fn notebook_key(node_id: i64) -> String {
    format!("notebook_seen:{node_id}")
}

fn record_answer(
    data: Option<&Path>,
    node_id: i64,
    tool: &str,
    asked: &words::Asked,
    allow: bool,
    why: &str,
    by: &str,
) {
    static WRITE: Mutex<()> = Mutex::new(());
    let Some(data) = data else {
        return;
    };
    let line = serde_json::json!({
        "at": utc_now(),
        "node_id": node_id,
        "request_id": asked.id,
        "tool": tool,
        "title": asked.title,
        "target": asked.target,
        "detail": asked.detail,
        "answer": if allow { "허락" } else { "거절" },
        "why": why,
        "by": by,
    });
    let _g = lock(&WRITE);
    let r = std::fs::create_dir_all(data).and_then(|()| {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(data.join(PERMISSION_LOG))?;
        f.write_all(format!("{line}\n").as_bytes())
    });
    if let Err(e) = r {
        eprintln!(
            "dndr daemon: {}",
            t!(
                "노드 {node_id}의 허락 답을 기록하지 못했다: {e}",
                node_id = node_id,
                e = e
            )
        );
    }
}

fn utc_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (days, rest) = (secs / 86_400, secs % 86_400);
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

fn preview(text: &str) -> String {
    let one_line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let mut p: String = one_line.chars().take(PREVIEW_CHARS).collect();
    if one_line.chars().count() > PREVIEW_CHARS {
        p.push('…');
    }
    p
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use dendra_core::adapter::{EventStream, Opened};
    use dendra_core::store::NewNode;
    use std::io;
    use std::path::PathBuf;

    struct FakeAdapter {
        spawn_delay: Duration,
        state: Arc<FakeState>,
    }

    #[derive(Default)]
    struct FakeState {
        interrupted: AtomicBool,
        killed: AtomicBool,
        opening: AtomicBool,
        hold_open: AtomicBool,
        hold_init: AtomicBool,
        fail_open: AtomicBool,
        kill_fails: AtomicBool,
    }

    struct FakeControl(Arc<FakeState>);
    struct FakeEvents {
        state: Arc<FakeState>,
        sent_init: bool,
        ended: bool,
    }

    impl Adapter for FakeAdapter {
        fn provider(&self) -> &'static str {
            "claude"
        }
        fn fixes_session_id(&self) -> bool {
            false
        }
        fn open(&self, _req: &OpenRequest<'_>) -> Result<Opened, String> {
            self.state.opening.store(true, Ordering::SeqCst);
            std::thread::sleep(self.spawn_delay);
            let until = Instant::now() + Duration::from_secs(60);
            while self.state.hold_open.load(Ordering::SeqCst) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
            if self.state.fail_open.load(Ordering::SeqCst) {
                return Err("가짜 띄우기 실패".into());
            }
            Ok(Opened {
                control: Arc::new(FakeControl(Arc::clone(&self.state))),
                events: Box::new(FakeEvents {
                    state: Arc::clone(&self.state),
                    sent_init: false,
                    ended: false,
                }),
            })
        }
    }

    impl Control for FakeControl {
        fn pid(&self) -> u32 {
            1
        }
        fn send(&self, _text: &str) -> io::Result<()> {
            Ok(())
        }
        fn interrupt(&self) -> io::Result<()> {
            self.0.interrupted.store(true, Ordering::SeqCst);
            Ok(())
        }
        fn close_input(&self) {}
        fn wait_exit(&self, _timeout: Duration) -> bool {
            true
        }
        fn kill_tree(&self) -> io::Result<()> {
            std::thread::sleep(Duration::from_millis(50));
            self.0.killed.store(true, Ordering::SeqCst);
            if self.0.kill_fails.load(Ordering::SeqCst) {
                return Err(io::Error::other("가짜로 남은 프로세스"));
            }
            Ok(())
        }
        fn stderr_tail(&self) -> String {
            String::new()
        }
    }

    impl EventStream for FakeEvents {
        fn next_event(&mut self) -> io::Result<Option<Event>> {
            if !self.sent_init {
                let until = Instant::now() + Duration::from_secs(60);
                while self.state.hold_init.load(Ordering::SeqCst) && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(5));
                }
                self.sent_init = true;
                return Ok(Some(Event::Init {
                    session_id: "S".into(),
                }));
            }
            loop {
                if self.ended || self.state.killed.load(Ordering::SeqCst) {
                    return Ok(None);
                }
                if self.state.interrupted.load(Ordering::SeqCst) {
                    self.ended = true;
                    return Ok(Some(Event::TurnEnd(TurnEnd {
                        outcome: "aborted_streaming".into(),
                        subtype: "error_during_execution".into(),
                        is_error: true,
                        text: String::new(),
                        cost_usd: None,
                        duration_ms: None,
                        usage: None,
                        denied: Vec::new(),
                    })));
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    fn sessions(spawn_delay: Duration) -> (Arc<Sessions>, Arc<FakeState>, i64) {
        let store = Store::open_in_memory().unwrap();
        let n = store
            .add_node(&NewNode {
                parent_id: None,
                kind: "card".into(),
                title: "가짜".into(),
            })
            .unwrap();
        store
            .attach_session(n.id, "claude", "S", r"C:\작업 폴더")
            .unwrap();
        let state = Arc::new(FakeState::default());
        let adapter = FakeAdapter {
            spawn_delay,
            state: Arc::clone(&state),
        };
        (
            Arc::new(Sessions::new(
                store,
                Box::new(adapter),
                Backup::new(std::env::temp_dir().join("dendra 시험 쓰지 않는 사본")),
            )),
            state,
            n.id,
        )
    }

    #[test]
    fn 쓰는_중인_답은_숨길_것을_빼고_보인다() {
        let t0 = Instant::now();
        let mut d = Draft::default();
        assert_eq!(d.add("", true, t0), None);
        assert_eq!(d.add("마감은 ", false, t0).as_deref(), Some("마감은 "));
        assert_eq!(d.add("25일", false, t0 + Duration::from_millis(40)), None);
        assert_eq!(
            d.add("입니다", false, t0 + DRAFT_EVERY).as_deref(),
            Some("마감은 25일입니다")
        );
        assert_eq!(
            d.add("둘째", true, t0 + DRAFT_EVERY * 2).as_deref(),
            Some("둘째")
        );
        for (text, shown) in [
            ("답입니다.\n\n<!-- result: 마감을", "답입니다.\n\n"),
            ("답입니다.\n<!", "답입니다.\n"),
            ("답 <!-- 가 --> 끝", "답 <!-- 가 --> 끝"),
            ("좋습니다.\n```dendra-check\nok", "좋습니다.\n"),
            ("첫 줄\n파일은 C:\\Users\\가\\.cla", "첫 줄\n"),
            ("첫 줄\n파일은 C:/Us", "첫 줄\n"),
            ("1. 하나\n2. 둘", "1. 하나\n2. 둘"),
        ] {
            assert_eq!(draft_shown(text), shown, "{text}");
        }
    }

    #[test]
    fn 띄우는_중에_stop하면_끝날_때까지_기다린다() {
        let (s, state, id) = sessions(Duration::ZERO);
        state.hold_open.store(true, Ordering::SeqCst);
        let s2 = Arc::clone(&s);
        let sender = std::thread::spawn(move || s2.send(id, "안녕", &TurnOptions::default()));
        let until = Instant::now() + Duration::from_secs(30);
        while !state.opening.load(Ordering::SeqCst) {
            assert!(Instant::now() < until, "open에 들어오지 않았다");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(s.runs().get(&id).is_some_and(|r| r.control.is_none()));
        let releaser = {
            let (s, state) = (Arc::clone(&s), Arc::clone(&state));
            std::thread::spawn(move || {
                let until = Instant::now() + Duration::from_secs(30);
                while !s
                    .runs()
                    .get(&id)
                    .is_some_and(|r| r.stop.load(Ordering::SeqCst))
                    && Instant::now() < until
                {
                    std::thread::sleep(Duration::from_millis(5));
                }
                state.hold_open.store(false, Ordering::SeqCst);
            })
        };
        s.stop(id).unwrap();
        releaser.join().unwrap();
        assert!(
            state.killed.load(Ordering::SeqCst),
            "stop이 끝나기 전에 돌아왔다"
        );
        let r = sender.join().unwrap();
        assert!(r.is_err(), "{r:?}");
        assert!(s.runs().is_empty());
        assert!(s.stop(id).is_err());
    }

    #[test]
    fn 첫_턴이_뜨는_사이에는_적힌_쪽이_바뀌지_않는다() {
        use dendra_core::agent::Side;
        use dendra_core::proto::Response;
        use dendra_core::proto::agents::AgentsOp;
        let (s, state, id) = sessions(Duration::ZERO);
        let s = Arc::new(Arc::into_inner(s).unwrap().with_codex(
            Box::new(dendra_core::adapter::codex::CodexAdapter::default()),
            Box::new(|| [None, None]),
        ));
        s.store().set_setting("agent_pick:1", "codex").unwrap();
        assert_eq!(id, 1);
        let reading = TurnOptions {
            permission_mode: Some("plan".into()),
            ..TurnOptions::default()
        };
        assert_eq!(s.decide(id, &reading).unwrap().unwrap().side, Side::Codex);
        state.hold_init.store(true, Ordering::SeqCst);
        let sender = {
            let (s, o) = (Arc::clone(&s), reading.clone());
            let o = TurnOptions {
                max_budget_cents: Some(50),
                ..o
            };
            std::thread::spawn(move || s.send(id, "안녕", &o))
        };
        let until = Instant::now() + Duration::from_secs(30);
        while !s.runs().get(&id).is_some_and(|r| r.control.is_some()) {
            assert!(Instant::now() < until, "뜨지 않았다");
            std::thread::sleep(Duration::from_millis(5));
        }
        let side = || s.store().get_node(id).unwrap().unwrap().provider.unwrap();
        assert!(!s.store().session_started(id).unwrap());
        assert_eq!(side(), "claude");
        s.settle(id, &reading).unwrap();
        assert_eq!(side(), "claude");
        let pick = AgentsOp::Pick {
            node: Some(id),
            card: None,
            side: Some(Side::Codex),
        };
        assert!(matches!(
            crate::agents::handle(&s, &pick),
            Response::Error { .. }
        ));
        assert_eq!(side(), "claude");

        state.hold_init.store(false, Ordering::SeqCst);
        while !s.store().session_started(id).unwrap() {
            assert!(Instant::now() < until, "턴이 시작되지 않았다");
            std::thread::sleep(Duration::from_millis(5));
        }
        s.stop(id).unwrap();
        let _ = sender.join().unwrap();
        assert_eq!(s.settle(id, &reading).unwrap().unwrap().side, Side::Claude);
        assert_eq!(side(), "claude");
    }

    #[test]
    fn 클라이언트가_끊기면_턴을_중단한다() {
        let (s, state, id) = sessions(Duration::from_millis(100));
        let closed = AtomicBool::new(false);
        let done = AtomicBool::new(false);
        let report = std::thread::scope(|sc| {
            sc.spawn(|| s.watch_client(id, &|| closed.load(Ordering::SeqCst), &done));
            sc.spawn(|| {
                std::thread::sleep(Duration::from_millis(400));
                closed.store(true, Ordering::SeqCst);
            });
            let r = s.send(id, "안녕", &TurnOptions::default());
            done.store(true, Ordering::SeqCst);
            r
        })
        .unwrap();
        assert!(state.interrupted.load(Ordering::SeqCst));
        assert_eq!(report.outcome, "aborted_streaming");
        assert!(
            state.killed.load(Ordering::SeqCst),
            "턴 뒤 프로세스를 내리지 않았다"
        );
    }

    #[test]
    fn 데몬이_끝나며_끊은_턴은_daemon_stopped다() {
        let (s, state, id) = sessions(Duration::ZERO);
        let report = std::thread::scope(|sc| {
            let turn = sc.spawn(|| s.send(id, "안녕", &TurnOptions::default()));
            let until = Instant::now() + Duration::from_secs(30);
            while !s.runs().get(&id).is_some_and(|r| r.control.is_some()) {
                assert!(Instant::now() < until, "턴이 시작하지 않았다");
                std::thread::sleep(Duration::from_millis(5));
            }
            std::thread::sleep(Duration::from_millis(100));
            s.stop_all();
            turn.join().unwrap()
        })
        .unwrap();
        assert!(state.killed.load(Ordering::SeqCst));
        assert_eq!(report.outcome, "daemon_stopped");
    }

    #[test]
    fn 클라이언트가_붙어_있으면_중단하지_않는다() {
        let (s, state, id) = sessions(Duration::ZERO);
        let done = AtomicBool::new(false);
        std::thread::scope(|sc| {
            sc.spawn(|| s.watch_client(id, &|| false, &done));
            std::thread::sleep(Duration::from_millis(300));
            done.store(true, Ordering::SeqCst);
        });
        assert!(!state.interrupted.load(Ordering::SeqCst));
    }

    fn web_send(
        server: &crate::web::Server,
        node_id: i64,
        message: &str,
        stop_after: Option<&str>,
    ) -> Vec<(String, serde_json::Value)> {
        use std::io::{BufRead, BufReader, Write};
        let port = server.port;
        let (cookie, key) = server.test_window();
        let body = serde_json::json!({ "node_id": node_id, "message": message }).to_string();
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        write!(
            s,
            "POST /api/session/send HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{cookie}\r\n{key}\r\n\
             Origin: http://127.0.0.1:{port}\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut r = BufReader::new(s);
        let mut line = String::new();
        r.read_line(&mut line).unwrap();
        assert!(line.starts_with("HTTP/1.1 200"), "{line}");
        let mut out = Vec::new();
        let mut name = String::new();
        loop {
            line.clear();
            if r.read_line(&mut line).unwrap() == 0 {
                return out;
            }
            if let Some(n) = line.strip_prefix("event: ") {
                name = n.trim().to_string();
            } else if let Some(d) = line.strip_prefix("data: ") {
                out.push((name.clone(), serde_json::from_str(d.trim()).unwrap()));
                if name == "end" || stop_after == Some(name.as_str()) {
                    return out;
                }
            }
        }
    }

    #[test]
    fn 웹_보내기는_대장에_적고_응답을_흘려보낸다() {
        let tmp = crate::scratch::Scratch::new("웹 보내기");
        let root = tmp.to_path_buf();
        let cwd = root.join(r"작업 폴더\서비스 가");
        std::fs::create_dir_all(&cwd).unwrap();
        std::fs::write(cwd.join("고치지 못한 파일.txt"), "원래\n").unwrap();
        let cwd = paths::final_path(&cwd).unwrap();
        let store = Store::open_in_memory().unwrap();
        let node = store
            .add_node(&NewNode {
                parent_id: None,
                kind: "card".into(),
                title: "웹 카드".into(),
            })
            .unwrap();
        store
            .attach_session(node.id, "claude", "S", cwd.to_str().unwrap())
            .unwrap();
        let s = Arc::new(Sessions::new(
            store,
            Box::new(ScriptAdapter {
                cwd: cwd.clone(),
                fail_open: false,
            }),
            Backup::new(root.join("쓰지 않는 사본")),
        ));
        let server =
            crate::web::Server::start(Arc::clone(&s) as Arc<dyn crate::web::Source>).unwrap();
        let msg = "웹에서 보낸 메모.\n둘째 줄 \"따옴표\"";
        let ev = web_send(&server, node.id, msg, None);
        let names: Vec<&str> = ev.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            [
                "start",
                "assistant",
                "tool_done",
                "tool_done",
                "finishing",
                "end"
            ],
            "{ev:?}"
        );
        assert_eq!(ev[1].1["text"], "");
        assert_eq!(ev[1].1["tools"], 2);
        let steps = ev[1].1["steps"].as_array().unwrap();
        assert_eq!(steps[0]["doing"], "파일을 쓰는 중");
        assert_eq!(
            steps[0]["target"],
            dendra_core::paths::native(r"메모\새 파일.txt")
        );
        assert_eq!(steps[1]["done"], "파일을 고쳤습니다");
        assert_eq!(steps[1]["target"], "고치지 못한 파일.txt");
        assert_eq!(
            (&ev[2].1["id"], &ev[2].1["ok"]),
            (&"t1".into(), &true.into())
        );
        assert_eq!(
            (&ev[3].1["id"], &ev[3].1["ok"]),
            (&"t2".into(), &false.into())
        );
        let end = &ev[5].1;
        assert_eq!(end["type"], "turn", "{end}");
        assert_eq!(end["report"]["outcome"], "completed");
        let id = end["report"]["ledger_id"].as_i64().expect("대장 줄 id");
        let e = s.store().ledger_entry(id).unwrap().unwrap();
        assert_eq!(e.request, msg);
        assert_eq!(e.requester, os_user());
        assert_eq!(e.node_id, node.id);
        assert!(s.runs().is_empty());
        drop(server);
    }

    #[test]
    fn 웹_보내기를_띄운_창이_닫혀도_턴은_돈다() {
        let (s, state, id) = sessions(Duration::from_millis(50));
        let server =
            crate::web::Server::start(Arc::clone(&s) as Arc<dyn crate::web::Source>).unwrap();
        let ev = web_send(&server, id, "오래 걸리는 일", Some("start"));
        assert_eq!(ev.last().map(|(n, _)| n.as_str()), Some("start"), "{ev:?}");
        let until = Instant::now() + Duration::from_secs(30);
        while !s.runs().get(&id).is_some_and(|r| r.left) {
            assert!(Instant::now() < until, "창이 닫힌 것을 알아채지 못했다");
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(CLIENT_POLL * 2);
        assert!(
            !state.interrupted.load(Ordering::SeqCst),
            "창을 닫았다고 멈췄다"
        );
        assert!(!state.killed.load(Ordering::SeqCst));
        assert!(s.runs().contains_key(&id));
        s.interrupt(id).unwrap();
        let until = Instant::now() + Duration::from_secs(30);
        while !s.runs().is_empty() {
            assert!(Instant::now() < until, "멈춘 턴이 끝나지 않는다");
            std::thread::sleep(Duration::from_millis(20));
        }
        let turns = s.store().turns(id).unwrap();
        assert_eq!(turns.len(), 1);
    }

    struct ScriptAdapter {
        cwd: PathBuf,
        fail_open: bool,
    }
    struct ScriptEvents {
        cwd: PathBuf,
        step: usize,
    }

    impl Adapter for ScriptAdapter {
        fn provider(&self) -> &'static str {
            "claude"
        }
        fn fixes_session_id(&self) -> bool {
            false
        }
        fn open(&self, _req: &OpenRequest<'_>) -> Result<Opened, String> {
            if self.fail_open {
                return Err("claude를 띄울 수 없습니다: 시험".into());
            }
            Ok(Opened {
                control: Arc::new(FakeControl(Arc::new(FakeState::default()))),
                events: Box::new(ScriptEvents {
                    cwd: self.cwd.clone(),
                    step: 0,
                }),
            })
        }
    }

    struct OpenSpy(Arc<Mutex<Vec<String>>>);

    impl Adapter for OpenSpy {
        fn provider(&self) -> &'static str {
            "claude"
        }
        fn fixes_session_id(&self) -> bool {
            false
        }
        fn open(&self, req: &OpenRequest<'_>) -> Result<Opened, String> {
            self.0.lock().unwrap().push(format!("{:?}", req.open));
            Err("띄우지 않는다".into())
        }
    }

    #[test]
    fn 새_대화를_청한_턴은_같은_노드에_새_세션으로_시작한다() {
        let tmp = crate::scratch::Scratch::new("새 대화");
        let cwd = paths::final_path(&tmp).unwrap();
        let store = Store::open_in_memory().unwrap();
        let node = store
            .add_node(&NewNode {
                parent_id: None,
                kind: "request".into(),
                title: "새 대화".into(),
            })
            .unwrap();
        store
            .attach_session(node.id, "claude", "OLD", cwd.to_str().unwrap())
            .unwrap();
        store.begin_turn(node.id).unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s = Sessions::new(
            store,
            Box::new(OpenSpy(Arc::clone(&seen))),
            Backup::new(tmp.join("쓰지 않는 사본")),
        );
        let _ = s.send(node.id, "이어서", &TurnOptions::default());
        let fresh = TurnOptions {
            new_conversation: true,
            ..TurnOptions::default()
        };
        let _ = s.send(node.id, "새로", &fresh);
        let seen = seen.lock().unwrap();
        assert!(
            seen[0].starts_with("Resume") && seen[0].contains("OLD"),
            "{seen:?}"
        );
        assert!(
            seen[1].starts_with("Start") && !seen[1].contains("OLD"),
            "{seen:?}"
        );
        let sid = s
            .store()
            .get_node(node.id)
            .unwrap()
            .unwrap()
            .native_session_id;
        assert!(sid.is_some_and(|v| v != "OLD"));
    }

    impl EventStream for ScriptEvents {
        fn next_event(&mut self) -> io::Result<Option<Event>> {
            self.step += 1;
            let path = |p: &str| {
                self.cwd
                    .join(dendra_core::paths::native(p))
                    .to_string_lossy()
                    .into_owned()
            };
            Ok(Some(match self.step {
                1 => Event::Init {
                    session_id: "S".into(),
                },
                2 => Event::Assistant {
                    uuid: "U1".into(),
                    text: "[도구: Write] [도구: Edit]".into(),
                    edits: vec![
                        FileEdit {
                            tool_use_id: "t1".into(),
                            tool: "Write".into(),
                            path: path(r"메모\새 파일.txt"),
                        },
                        FileEdit {
                            tool_use_id: "t2".into(),
                            tool: "Edit".into(),
                            path: path("고치지 못한 파일.txt"),
                        },
                    ],
                    parts: vec![
                        Part::Thinking,
                        Part::Tool {
                            id: "t1".into(),
                            name: "Write".into(),
                            input: serde_json::json!({ "file_path": path(r"메모\새 파일.txt") }),
                        },
                        Part::Tool {
                            id: "t2".into(),
                            name: "Edit".into(),
                            input: serde_json::json!({ "file_path": path("고치지 못한 파일.txt") }),
                        },
                    ],
                    model: None,
                },
                3 => {
                    std::fs::create_dir_all(self.cwd.join("메모"))?;
                    std::fs::write(
                        self.cwd
                            .join(dendra_core::paths::native(r"메모\새 파일.txt")),
                        "사과\n",
                    )?;
                    std::fs::write(self.cwd.join("셸이 쓴 파일.txt"), "셸\n")?;
                    Event::ToolResults(vec![
                        dendra_core::adapter::ToolResult {
                            tool_use_id: "t1".into(),
                            is_error: false,
                        },
                        dendra_core::adapter::ToolResult {
                            tool_use_id: "t2".into(),
                            is_error: true,
                        },
                    ])
                }
                4 => Event::TurnEnd(TurnEnd {
                    outcome: "completed".into(),
                    subtype: "success".into(),
                    is_error: false,
                    text: std::fs::read_to_string(self.cwd.join("답.txt"))
                        .unwrap_or_else(|_| "끝".into()),
                    cost_usd: Some(0.004),
                    duration_ms: Some(2760),
                    usage: Some(dendra_core::adapter::Usage {
                        input_tokens: 4,
                        output_tokens: 130,
                        cache_creation_input_tokens: 19665,
                        cache_read_input_tokens: 5049,
                    }),
                    denied: Vec::new(),
                }),
                _ => return Ok(None),
            }))
        }
    }

    fn git_init(dir: &Path) -> bool {
        let git = |args: &[&str]| {
            std::process::Command::new("git")
                .args(["-c", "user.name=시험", "-c", "user.email=t@example.com"])
                .args(args)
                .current_dir(dir)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        };
        git(&["init", "-q"]) && git(&["add", "-A"]) && git(&["commit", "-q", "-m", "처음"])
    }

    #[test]
    fn send마다_대장에_한_줄을_적는다() {
        let tmp = crate::scratch::Scratch::new("대장");
        let root = tmp.to_path_buf();
        let cwd = root.join(dendra_core::paths::native(r"작업 폴더\서비스 가"));
        std::fs::create_dir_all(&cwd).unwrap();
        std::fs::write(cwd.join("고치지 못한 파일.txt"), "원래\n").unwrap();
        let has_git = git_init(&cwd);
        let cwd = paths::final_path(&cwd).unwrap();

        let store = Store::open_in_memory().unwrap();
        let node = store
            .add_node(&NewNode {
                parent_id: None,
                kind: "card".into(),
                title: "대장 카드".into(),
            })
            .unwrap();
        store
            .attach_session(node.id, "claude", "S", cwd.to_str().unwrap())
            .unwrap();
        let backup = Backup::new(root.join("쓰지 않는 사본"));
        let s = Sessions::new(
            store,
            Box::new(ScriptAdapter {
                cwd: cwd.clone(),
                fail_open: false,
            }),
            backup,
        );
        let msg = "메모를 써 줘.\n둘째 줄 \"따옴표\"";
        let r = s.send(node.id, msg, &TurnOptions::default()).unwrap();
        let id = r.ledger_id.expect("대장 줄 id");
        let e = s.store().ledger_entry(id).unwrap().unwrap();
        assert_eq!(e.request, msg);
        assert_eq!(e.requester, os_user());
        assert_ne!(e.requester, "알 수 없음");
        assert_eq!(e.node_id, node.id);
        assert_eq!(e.turn_id, Some(r.turn_id));
        assert_eq!(e.session_id.as_deref(), Some("S"));
        assert_eq!(e.request_type, None);
        assert_eq!(e.duration_ms, Some(2760));
        assert!(e.wall_ms >= 0);
        assert_eq!(e.usage.unwrap().total(), 4 + 130 + 19665 + 5049);
        assert_eq!(e.cost_usd, Some(0.004));
        assert_eq!((e.outcome.as_str(), e.is_error), ("completed", false));
        assert_eq!(e.result_text, "끝");
        assert_eq!(e.git_checked, has_git);
        let files: Vec<(&str, bool, bool)> = e
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.tool, f.git))
            .collect();
        let memo = dendra_core::paths::native(r"메모\새 파일.txt");
        if has_git {
            assert_eq!(
                files,
                [
                    (memo.as_str(), true, true),
                    ("셸이 쓴 파일.txt", false, true)
                ]
            );
        } else {
            eprintln!("git이 없어 도구 호출만 본다");
            assert_eq!(files, [(memo.as_str(), true, false)]);
        }

        let s = Sessions::new(
            Store::open_in_memory().unwrap(),
            Box::new(ScriptAdapter {
                cwd: cwd.clone(),
                fail_open: true,
            }),
            Backup::new(root.join("쓰지 않는 사본")),
        );
        let node = s
            .store()
            .add_node(&NewNode {
                parent_id: None,
                kind: "card".into(),
                title: "띄우지 못함".into(),
            })
            .unwrap();
        s.store()
            .attach_session(node.id, "claude", "S2", cwd.to_str().unwrap())
            .unwrap();
        let err = s
            .send(node.id, "안녕", &TurnOptions::default())
            .unwrap_err();
        let (rows, total) = s.store().ledger_list(None, None).unwrap();
        assert_eq!(total, 1);
        let e = s.store().ledger_entry(rows[0].id).unwrap().unwrap();
        assert_eq!((e.outcome.as_str(), e.is_error), ("not_started", true));
        assert_eq!(e.result_text, err);
        assert_eq!((e.turn_id, e.usage, e.duration_ms), (None, None, None));
        assert!(e.files.is_empty());
        assert_eq!(e.request, "안녕");

        assert!(s.send(node.id, "  ", &TurnOptions::default()).is_err());
        assert_eq!(s.store().ledger_list(None, None).unwrap().1, 1);
        drop(s);
    }

    #[test]
    fn 미리보기는_한_줄로_자른다() {
        assert_eq!(preview("가\n나"), "가 나");
        let long = "가".repeat(300);
        let p = preview(&long);
        assert_eq!(p.chars().count(), PREVIEW_CHARS + 1);
        assert!(p.ends_with('…'));
    }

    struct ProfileAdapter(Arc<Mutex<Option<SessionProfile>>>, &'static str);

    impl Adapter for ProfileAdapter {
        fn provider(&self) -> &'static str {
            self.1
        }
        fn fixes_session_id(&self) -> bool {
            false
        }
        fn open(&self, req: &OpenRequest<'_>) -> Result<Opened, String> {
            *self.0.lock().unwrap() = Some(req.profile.clone());
            Err("시험: 띄우지 않는다".into())
        }
    }

    #[test]
    fn 답이_쓴_수첩_줄은_사람이_시작한_턴에만_적는다() {
        let tmp = crate::scratch::Scratch::new("쓴 지식");
        let root = tmp.to_path_buf();
        let cwd = root.join("작업 폴더");
        let repo = root.join("회사 저장소");
        std::fs::create_dir_all(&cwd).unwrap();
        std::fs::create_dir_all(repo.join("company").join("rules")).unwrap();
        std::fs::write(
            repo.join("company").join("rules").join("work.md"),
            "---\nkind: rule\n---\n# 일하는 기준\n\n- 환불 접수는 영업일 14일 안에 끝낸다\n",
        )
        .unwrap();
        std::fs::write(
            repo.join("company").join("facts.md"),
            "- 환불 기한: 7일\n- 전화: 02-123-4567\n",
        )
        .unwrap();
        if !git_init(&repo) {
            return;
        }
        std::fs::write(
            cwd.join("답.txt"),
            "환불 기한은 7일입니다.\n환불 접수는 영업일 14일 안입니다.",
        )
        .unwrap();
        let cwd = paths::final_path(&cwd).unwrap();
        let store = Store::open_in_memory().unwrap();
        store
            .set_setting(
                dendra_core::store::SETTING_KNOWLEDGE_REPO,
                repo.to_str().unwrap(),
            )
            .unwrap();
        let node = store
            .add_node(&NewNode {
                parent_id: None,
                kind: "card".into(),
                title: "환불 안내".into(),
            })
            .unwrap();
        store
            .attach_session(node.id, "claude", "S", cwd.to_str().unwrap())
            .unwrap();
        let s = Sessions::new(
            store,
            Box::new(ScriptAdapter {
                cwd: cwd.clone(),
                fail_open: false,
            }),
            Backup::new(root.join("사본")),
        )
        .with_data(root.join("data"));
        let used = |turn: i64| {
            crate::used::of_node(&s, node.id)
                .unwrap()
                .into_iter()
                .find(|u| u.turn_id == turn)
                .map(|u| u.items.into_iter().map(|i| i.line).collect::<Vec<_>>())
        };
        let r = s
            .send(node.id, "환불은 언제까지야?", &TurnOptions::default())
            .unwrap();
        let rule = "환불 접수는 영업일 14일 안에 끝낸다";
        assert_eq!(
            used(r.turn_id),
            Some(vec!["환불 기한: 7일".to_string(), rule.to_string()])
        );
        let d = crate::used::detail(&s, node.id, r.turn_id).unwrap();
        assert_eq!((d[0].by.as_str(), d[0].gone), ("시험", false), "{d:?}");
        assert_eq!(
            (d[1].by.as_str(), d[1].gone, d[1].place.as_str()),
            ("시험", false, "일하는 기준"),
            "{d:?}"
        );
        assert!(
            crate::used::detail(&s, node.id + 1, r.turn_id)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            crate::used::counts(&s, &s.knowledge_repo().unwrap().unwrap())
                [&(false, "환불 기한: 7일".to_string())]
                .0,
            1
        );
        let by = RunBy {
            via: vec![999],
            ..RunBy::person()
        };
        let r = s
            .send_as(node.id, "다시", &TurnOptions::default(), &by, &|_| {})
            .unwrap();
        assert_eq!(used(r.turn_id), None);
    }

    #[test]
    fn 세션을_띄울_때_회사_설정을_넘긴다() {
        let tmp = crate::scratch::Scratch::new("세션 설정");
        let root = tmp.to_path_buf();
        let cwd = root.join(dendra_core::paths::native(r"작업 폴더\서비스 가"));
        let repo = root.join(dendra_core::paths::native(r"회사 저장소\지식"));
        let data = root.join(dendra_core::paths::native(r"자료 폴더\Dendra"));
        std::fs::create_dir_all(&cwd).unwrap();
        std::fs::create_dir_all(repo.join(dendra_core::paths::native(r"company\rules"))).unwrap();
        std::fs::create_dir_all(repo.join(dendra_core::paths::native(r"company\session"))).unwrap();
        std::fs::write(
            repo.join(dendra_core::paths::native(r"company\rules\보안.md")),
            "---\nkind: rule\nrequired: true\n---\n# 보안\n- 비밀을 적지 않는다.\n",
        )
        .unwrap();
        std::fs::write(
            repo.join(dendra_core::paths::native(r"company\session\mcp.json")),
            r#"{"mcpServers": {"회사 문서": {"command": "문서.exe"}}}"#,
        )
        .unwrap();
        let store = Store::open_in_memory().unwrap();
        store
            .set_setting(
                dendra_core::store::SETTING_KNOWLEDGE_REPO,
                repo.to_str().unwrap(),
            )
            .unwrap();
        let node = store
            .add_node(&NewNode {
                parent_id: None,
                kind: "card".into(),
                title: "설정 카드".into(),
            })
            .unwrap();
        store
            .attach_session(node.id, "claude", "S", cwd.to_str().unwrap())
            .unwrap();
        let got = Arc::new(Mutex::new(None));
        let s = Sessions::new(
            store,
            Box::new(ProfileAdapter(Arc::clone(&got), "claude")),
            Backup::new(root.join("사본")),
        )
        .with_data(data.clone());
        assert!(s.send(node.id, "안녕", &TurnOptions::default()).is_err());
        let p = got.lock().unwrap().clone().expect("프로필");
        let prompt = std::fs::read_to_string(p.append_prompt_file.unwrap()).unwrap();
        assert!(prompt.contains("## company/rules/보안.md"), "{prompt}");
        assert!(
            p.settings_file
                .as_ref()
                .unwrap()
                .starts_with(data.join("session"))
        );
        let settings = std::fs::read_to_string(p.settings_file.unwrap()).unwrap();
        assert!(
            settings.contains("\"autoMemoryEnabled\": false"),
            "{settings}"
        );
        let parent = root.join("작업 폴더").to_string_lossy().replace('\\', "/");
        assert!(
            settings.contains(&format!("\"{parent}/CLAUDE.md\"")),
            "{settings}"
        );
        assert!(!settings.contains("서비스 가/CLAUDE.md"), "{settings}");
        let mcp = std::fs::read_to_string(p.mcp_config_file.unwrap()).unwrap();
        assert!(mcp.contains("회사 문서"), "{mcp}");
    }

    #[test]
    fn codex_세션은_전역_agents_md를_알린다() {
        let tmp = crate::scratch::Scratch::new("코덱스 알림");
        let root = tmp.to_path_buf();
        let cwd = root.join(dendra_core::paths::native(r"작업 폴더\서비스 나"));
        let home = root.join(dendra_core::paths::native(r"홈 폴더\김 직원"));
        std::fs::create_dir_all(&cwd).unwrap();
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        std::fs::write(
            home.join(dendra_core::paths::native(r".codex\AGENTS.md")),
            "# 말투\n- 짧게.\n",
        )
        .unwrap();
        for (agent, expect) in [("codex", true), ("claude", false)] {
            let store = Store::open_in_memory().unwrap();
            let node = store
                .add_node(&NewNode {
                    parent_id: None,
                    kind: "card".into(),
                    title: "코덱스 카드".into(),
                })
                .unwrap();
            store
                .attach_session(node.id, agent, "S", cwd.to_str().unwrap())
                .unwrap();
            store
                .set_setting(
                    dendra_core::store::SETTING_KNOWLEDGE_REPO,
                    root.join("없는 지식 저장소").to_str().unwrap(),
                )
                .unwrap();
            let s = Sessions::new(
                store,
                Box::new(ProfileAdapter(Arc::new(Mutex::new(None)), agent)),
                Backup::new(root.join("사본")),
            )
            .with_data(root.join(dendra_core::paths::native(r"자료 폴더\Dendra")))
            .with_user_home(dendra_core::personal::scan::Home::at(&home));
            let e = s
                .send(node.id, "안녕", &TurnOptions::default())
                .unwrap_err();
            assert_eq!(
                e.contains("AGENTS.md에 적어 둔 내 지침"),
                expect,
                "{agent}: {e}"
            );
        }
    }

    #[derive(Default)]
    struct PermState {
        answers: Mutex<Vec<(String, PermissionAnswer)>>,
        asked_open: Mutex<Option<bool>>,
        interrupted: AtomicBool,
        killed: AtomicBool,
        hold_until_interrupt: AtomicBool,
    }
    struct PermAdapter {
        cwd: PathBuf,
        state: Arc<PermState>,
    }
    struct PermControl(Arc<PermState>);
    struct PermEvents {
        cwd: PathBuf,
        state: Arc<PermState>,
        step: usize,
    }

    impl Adapter for PermAdapter {
        fn provider(&self) -> &'static str {
            "claude"
        }
        fn fixes_session_id(&self) -> bool {
            false
        }
        fn open(&self, req: &OpenRequest<'_>) -> Result<Opened, String> {
            *self.state.asked_open.lock().unwrap() = Some(req.ask_permission);
            Ok(Opened {
                control: Arc::new(PermControl(Arc::clone(&self.state))),
                events: Box::new(PermEvents {
                    cwd: self.cwd.clone(),
                    state: Arc::clone(&self.state),
                    step: 0,
                }),
            })
        }
    }

    impl Control for PermControl {
        fn pid(&self) -> u32 {
            1
        }
        fn send(&self, _text: &str) -> io::Result<()> {
            Ok(())
        }
        fn interrupt(&self) -> io::Result<()> {
            self.0.interrupted.store(true, Ordering::SeqCst);
            Ok(())
        }
        fn close_input(&self) {}
        fn wait_exit(&self, _timeout: Duration) -> bool {
            true
        }
        fn kill_tree(&self) -> io::Result<()> {
            self.0.killed.store(true, Ordering::SeqCst);
            Ok(())
        }
        fn stderr_tail(&self) -> String {
            String::new()
        }
        fn answer_permission(&self, request_id: &str, answer: &PermissionAnswer) -> io::Result<()> {
            self.0
                .answers
                .lock()
                .unwrap()
                .push((request_id.to_string(), answer.clone()));
            Ok(())
        }
    }

    fn memo_input(cwd: &Path) -> serde_json::Value {
        serde_json::json!({
            "file_path": cwd.join("메모 파일.txt").to_string_lossy(),
            "content": "안녕\n둘째 줄",
        })
    }

    impl EventStream for PermEvents {
        fn next_event(&mut self) -> io::Result<Option<Event>> {
            self.step += 1;
            let input = memo_input(&self.cwd);
            Ok(Some(match self.step {
                1 => Event::Init {
                    session_id: "S".into(),
                },
                2 => Event::Assistant {
                    uuid: "U1".into(),
                    text: "[도구: Write]".into(),
                    edits: vec![],
                    parts: vec![Part::Tool {
                        id: "t1".into(),
                        name: "Write".into(),
                        input: input.clone(),
                    }],
                    model: None,
                },
                3 => Event::Permission(PermissionAsk {
                    request_id: "req-1".into(),
                    tool: "Write".into(),
                    input,
                    tool_use_id: Some("t1".into()),
                    description: Some("메모 파일.txt".into()),
                }),
                4 => {
                    let until = Instant::now() + Duration::from_secs(60);
                    let answer = loop {
                        if let Some(a) = self.state.answers.lock().unwrap().first().cloned() {
                            break Some(a.1);
                        }
                        if self.state.killed.load(Ordering::SeqCst) || Instant::now() > until {
                            break None;
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    };
                    let ok = matches!(answer, Some(PermissionAnswer::Allow { .. }));
                    if ok {
                        std::fs::write(self.cwd.join("메모 파일.txt"), "안녕\n둘째 줄")?;
                    }
                    Event::ToolResults(vec![dendra_core::adapter::ToolResult {
                        tool_use_id: "t1".into(),
                        is_error: !ok,
                    }])
                }
                5 => {
                    if self.state.hold_until_interrupt.load(Ordering::SeqCst) {
                        let until = Instant::now() + Duration::from_secs(60);
                        while !self.state.interrupted.load(Ordering::SeqCst)
                            && !self.state.killed.load(Ordering::SeqCst)
                            && Instant::now() < until
                        {
                            std::thread::sleep(Duration::from_millis(5));
                        }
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

    #[allow(clippy::type_complexity)]
    fn perm_sessions(
        name: &str,
    ) -> (
        crate::scratch::Scratch,
        Arc<Sessions>,
        Arc<PermState>,
        i64,
        PathBuf,
        PathBuf,
    ) {
        let tmp = crate::scratch::Scratch::new(&format!("허락 {name}"));
        let root = tmp.to_path_buf();
        let cwd = root.join(dendra_core::paths::native(r"작업 폴더\서비스 가"));
        std::fs::create_dir_all(&cwd).unwrap();
        let cwd = paths::final_path(&cwd).unwrap();
        let store = Store::open(&root.join("dendra.db")).unwrap();
        let node = store
            .add_node(&NewNode {
                parent_id: None,
                kind: "card".into(),
                title: "허락 카드".into(),
            })
            .unwrap();
        store
            .attach_session(node.id, "claude", "S", cwd.to_str().unwrap())
            .unwrap();
        let state = Arc::new(PermState::default());
        let s = Sessions::new(
            store,
            Box::new(PermAdapter {
                cwd: cwd.clone(),
                state: Arc::clone(&state),
            }),
            Backup::new(root.join("쓰지 않는 사본")),
        )
        .with_data(root.join(dendra_core::paths::native(r"자료 폴더\Dendra")));
        (tmp, Arc::new(s), state, node.id, cwd, root)
    }

    fn permission_log(root: &Path) -> Vec<serde_json::Value> {
        let f = root
            .join(dendra_core::paths::native(r"자료 폴더\Dendra"))
            .join(PERMISSION_LOG);
        std::fs::read_to_string(f)
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    #[test]
    fn 허락_요청은_사람이_누른_답만_에이전트에_가고_기록에_남는다() {
        let (_tmp, s, state, id, cwd, root) = perm_sessions("허락");
        let (tx, rx) = std::sync::mpsc::channel::<Progress>();
        let s2 = Arc::clone(&s);
        let sender = std::thread::spawn(move || {
            let on = move |p: Progress| {
                let _ = tx.send(p);
            };
            s2.send_asking(id, "메모를 써 줘", &TurnOptions::default(), &on)
        });
        let asked = loop {
            match rx
                .recv_timeout(Duration::from_secs(10))
                .expect("허락 요청이 오지 않았다")
            {
                Progress::Permission(a) => break a,
                Progress::Assistant { steps, .. } => {
                    assert_eq!(steps[0].doing, "파일을 쓰는 중");
                    assert_eq!(steps[0].target.as_deref(), Some("메모 파일.txt"));
                }
                _ => {}
            }
        };
        assert_eq!(asked.id, "req-1");
        assert_eq!(asked.title, "파일을 만들려 합니다");
        assert_eq!(asked.target.as_deref(), Some("메모 파일.txt"));
        assert_eq!(asked.preview.len(), 2);
        assert_eq!(asked.wait_secs, PERMISSION_WAIT.as_secs());
        std::thread::sleep(Duration::from_millis(100));
        assert!(state.answers.lock().unwrap().is_empty());
        assert!(s.answer_permission(id + 1, "req-1", true, false).is_err());
        assert!(s.answer_permission(id, "없는 요청", true, false).is_err());
        assert_eq!(s.answer_permission(id, "req-1", true, false), Ok(true));
        assert!(s.answer_permission(id, "req-1", false, false).is_err());
        let r = sender.join().unwrap().unwrap();
        assert_eq!(r.outcome, "completed");
        assert_eq!(*state.asked_open.lock().unwrap(), Some(true));
        let answers = state.answers.lock().unwrap().clone();
        assert_eq!(
            answers,
            [(
                "req-1".to_string(),
                PermissionAnswer::Allow {
                    input: memo_input(&cwd)
                }
            )]
        );
        assert_eq!(
            std::fs::read_to_string(cwd.join("메모 파일.txt")).unwrap(),
            "안녕\n둘째 줄"
        );
        let log = permission_log(&root);
        assert_eq!(log.len(), 1, "{log:?}");
        assert_eq!(log[0]["answer"], "허락");
        assert_eq!(log[0]["why"], "사람이 누름");
        assert_eq!(log[0]["node_id"], id);
        assert_eq!(log[0]["tool"], "Write");
        assert_eq!(log[0]["target"], "메모 파일.txt");
        assert_eq!(log[0]["by"], os_user());
        assert!(log[0]["at"].as_str().unwrap().ends_with('Z'));
        assert!(lock(&s.asks).is_empty());
        let until = Instant::now() + Duration::from_secs(30);
        while s.ask_threads.load(Ordering::SeqCst) > 0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(s.ask_threads.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn 허락_요청에_답이_없으면_거절로_끝난다() {
        let (_tmp, s, state, id, cwd, root) = perm_sessions("답 없음");
        let s = Arc::new(
            Arc::try_unwrap(s)
                .ok()
                .unwrap()
                .with_ask_wait(Duration::from_millis(150)),
        );
        let r = s
            .send_asking(id, "메모를 써 줘", &TurnOptions::default(), &|_| {})
            .unwrap();
        assert_eq!(r.outcome, "completed");
        let answers = state.answers.lock().unwrap().clone();
        assert_eq!(answers.len(), 1);
        assert!(
            matches!(&answers[0].1, PermissionAnswer::Deny { message } if message.contains("답하지 않아")),
            "{answers:?}"
        );
        assert!(!cwd.join("메모 파일.txt").exists());
        assert!(s.answer_permission(id, "req-1", true, false).is_err());
        let until = Instant::now() + Duration::from_secs(30);
        while s.ask_threads.load(Ordering::SeqCst) > 0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(s.ask_threads.load(Ordering::SeqCst), 0);
        let log = permission_log(&root);
        assert_eq!(
            (log.len(), &log[0]["answer"], &log[0]["why"]),
            (1, &"거절".into(), &"답이 없음".into())
        );
        assert_eq!(s.left_undone(id), None);
    }

    #[test]
    fn 묻지_않는_보내기는_허락_요청을_바로_거절한다() {
        let (_tmp, s, state, id, cwd, root) = perm_sessions("명령줄");
        let (tx, rx) = std::sync::mpsc::channel::<Progress>();
        let on = move |p: Progress| {
            let _ = tx.send(p);
        };
        let r = s
            .send_with(id, "메모를 써 줘", &TurnOptions::default(), &on)
            .unwrap();
        assert_eq!(r.outcome, "completed");
        assert_eq!(*state.asked_open.lock().unwrap(), Some(true));
        assert!(rx.try_iter().all(|p| !matches!(p, Progress::Permission(_))));
        let answers = state.answers.lock().unwrap().clone();
        assert!(
            matches!(&answers[..], [(_, PermissionAnswer::Deny { .. })]),
            "{answers:?}"
        );
        assert!(!cwd.join("메모 파일.txt").exists());
        assert_eq!(permission_log(&root)[0]["why"], "답할 사람이 없음");
        assert_eq!(s.left_undone(id), None);
    }

    #[test]
    fn 화면이_닫히면_기다리던_허락_요청은_거절된다() {
        let (_tmp, s, state, id, cwd, root) = perm_sessions("창 닫힘");
        state.hold_until_interrupt.store(true, Ordering::SeqCst);
        let closed = AtomicBool::new(false);
        let done = AtomicBool::new(false);
        let (asked_tx, asked_rx) = std::sync::mpsc::channel::<()>();
        let r = std::thread::scope(|sc| {
            sc.spawn(|| s.watch_client(id, &|| closed.load(Ordering::SeqCst), &done));
            sc.spawn(|| {
                let asked = asked_rx;
                let _ = asked.recv_timeout(Duration::from_secs(60));
                closed.store(true, Ordering::SeqCst);
            });
            let on = move |p: Progress| {
                if matches!(p, Progress::Permission(_)) {
                    let _ = asked_tx.send(());
                }
            };
            let r = s.send_asking(id, "메모를 써 줘", &TurnOptions::default(), &on);
            done.store(true, Ordering::SeqCst);
            r
        })
        .unwrap();
        assert_eq!(r.outcome, "completed");
        let answers = state.answers.lock().unwrap().clone();
        assert!(
            matches!(&answers[..], [(_, PermissionAnswer::Deny { message })] if message.contains("화면이 닫혀")),
            "{answers:?}"
        );
        assert!(state.interrupted.load(Ordering::SeqCst));
        assert!(!cwd.join("메모 파일.txt").exists());
        assert_eq!(permission_log(&root)[0]["why"], "창이 닫힘");
        let until = Instant::now() + Duration::from_secs(30);
        while s.ask_threads.load(Ordering::SeqCst) > 0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(s.ask_threads.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn 창이_닫히면_허락_요청은_거절하고_턴은_이어_간다() {
        let (_tmp, s, state, id, cwd, root) = perm_sessions("창 닫힘 이어 감");
        let closed = AtomicBool::new(false);
        let done = AtomicBool::new(false);
        let (asked_tx, asked_rx) = std::sync::mpsc::channel::<()>();
        let r = std::thread::scope(|sc| {
            sc.spawn(|| s.watch_window(id, &|| closed.load(Ordering::SeqCst), &done));
            sc.spawn(|| {
                let asked = asked_rx;
                let _ = asked.recv_timeout(Duration::from_secs(60));
                closed.store(true, Ordering::SeqCst);
            });
            let on = move |p: Progress| {
                if matches!(p, Progress::Permission(_)) {
                    let _ = asked_tx.send(());
                }
            };
            let r = s.send_asking(id, "메모를 써 줘", &TurnOptions::default(), &on);
            done.store(true, Ordering::SeqCst);
            r
        })
        .unwrap();
        assert_eq!(r.outcome, "completed");
        let answers = state.answers.lock().unwrap().clone();
        assert!(
            matches!(&answers[..], [(_, PermissionAnswer::Deny { message })] if message.contains("화면이 닫혀")),
            "{answers:?}"
        );
        assert!(
            !state.interrupted.load(Ordering::SeqCst),
            "창을 닫았다고 멈췄다"
        );
        assert!(!cwd.join("메모 파일.txt").exists());
        assert_eq!(permission_log(&root)[0]["why"], "창이 닫힘");
        let kept = Some((r.ledger_id.unwrap(), vec!["Write".to_string()]));
        assert_eq!(s.left_undone(id), kept);
        let shown = crate::web::Source::turn_left(&*s, id).unwrap();
        assert_eq!(
            shown,
            serde_json::json!({ "ledger": r.ledger_id, "tools": ["파일 고치기"] })
        );
        let again = Store::open(&root.join("dendra.db")).unwrap();
        assert!(
            again
                .setting(&left_key(id))
                .unwrap()
                .is_some_and(|v| !v.contains("메모"))
        );
        s.send_with(id, "다시", &TurnOptions::default(), &|_| {})
            .unwrap();
        assert_eq!(s.left_undone(id), None);
    }

    #[test]
    fn 창이_닫힌_뒤에_온_허락_요청은_바로_거절한다() {
        let (_tmp, s, state, id, cwd, root) = perm_sessions("닫힌 뒤 요청");
        assert!(
            s.ask_wait >= Duration::from_secs(60),
            "기다림이 짧으면 시험이 아니다"
        );
        let closed = AtomicBool::new(true);
        let done = AtomicBool::new(false);
        let started = Instant::now();
        let r = std::thread::scope(|sc| {
            sc.spawn(|| s.watch_window(id, &|| closed.load(Ordering::SeqCst), &done));
            let r = s.send_asking(id, "메모를 써 줘", &TurnOptions::default(), &|_| {});
            done.store(true, Ordering::SeqCst);
            r
        })
        .unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "{:?}",
            started.elapsed()
        );
        assert_eq!(r.outcome, "completed");
        let answers = state.answers.lock().unwrap().clone();
        assert!(
            matches!(&answers[..], [(_, PermissionAnswer::Deny { message })]
                if message.contains("화면이 닫혀") && message.contains("답의 맨 앞에 허락이 없어 하지 못한 일")),
            "{answers:?}"
        );
        assert_eq!(
            s.left_undone(id).map(|l| l.1),
            Some(vec!["Write".to_string()])
        );
        assert!(!state.interrupted.load(Ordering::SeqCst));
        assert!(!cwd.join("메모 파일.txt").exists());
        assert_eq!(permission_log(&root)[0]["why"], "창이 닫힘");
    }

    #[test]
    fn 사람이_거절한_것은_못_한_일로_남기지_않는다() {
        let (_tmp, s, _state, id, _cwd, _root) = perm_sessions("사람 거절");
        let closed = AtomicBool::new(false);
        let done = AtomicBool::new(false);
        let r = std::thread::scope(|sc| {
            sc.spawn(|| s.watch_window(id, &|| closed.load(Ordering::SeqCst), &done));
            let on = |p: Progress| {
                if let Progress::Permission(a) = p {
                    assert_eq!(s.answer_permission(id, &a.id, false, false), Ok(false));
                    closed.store(true, Ordering::SeqCst);
                }
            };
            let r = s.send_asking(id, "메모를 써 줘", &TurnOptions::default(), &on);
            done.store(true, Ordering::SeqCst);
            r
        })
        .unwrap();
        assert_eq!(r.outcome, "completed");
        assert_eq!(s.left_undone(id), None);
    }

    #[test]
    fn 기록_시각은_utc다() {
        let t = utc_now();
        assert_eq!(t.len(), 20, "{t}");
        assert!(
            t.starts_with("20") && t.ends_with('Z') && &t[10..11] == "T",
            "{t}"
        );
    }

    fn git_repo(dir: &Path) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("파일 하나.txt"), "가\n").unwrap();
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["add", "-A"],
            &[
                "-c",
                "user.name=시험",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "-qm",
                "처음",
            ],
        ] {
            let out = std::process::Command::new("git")
                .args(args)
                .current_dir(dir)
                .env_remove("GIT_DIR")
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}: {out:?}");
        }
    }

    #[test]
    fn 거둔_기록은_이어진_서비스_저장소의_것만_남는다() {
        let tmp = crate::scratch::Scratch::new("거둔 기록 지우기");
        let a = tmp.join("저장소 가").join("결제 서버");
        let b = tmp.join("저장소 나").join("결제 서버");
        git_repo(&a);
        git_repo(&b);
        let (s, _, _) = sessions(Duration::ZERO);
        let add = |repo: &Path| {
            let r = crate::cards::handle(
                &dendra_core::proto::Request::ServiceAdd {
                    name: "결제".into(),
                    repo: repo.to_str().unwrap().into(),
                },
                &s,
            );
            assert!(
                matches!(r, dendra_core::proto::Response::Services { .. }),
                "{r:?}"
            );
        };
        add(&a);
        let ka = mark_setting(&dendra_core::isolate::mark_key(&a).unwrap());
        let kb = mark_setting(&dendra_core::isolate::mark_key(&b).unwrap());
        let gone = mark_setting(r"c:\없는 폴더\저장소\.git");
        {
            let st = s.store();
            for k in [&ka, &kb, &gone] {
                st.set_setting(k, "clean 0").unwrap();
            }
            st.set_setting("다른 설정", "그대로").unwrap();
            assert_eq!(prune_marks(&st).unwrap(), 2);
            assert_eq!(st.setting_keys(MARK_PREFIX).unwrap(), vec![ka.clone()]);
            st.set_setting(&kb, "clean 0").unwrap();
        }
        add(&b);
        let st = s.store();
        assert_eq!(st.setting_keys(MARK_PREFIX).unwrap(), vec![kb]);
        assert_eq!(st.setting("다른 설정").unwrap().as_deref(), Some("그대로"));
    }

    #[cfg(windows)]
    #[test]
    fn 레이블을_바꿀_권한이_없으면_서비스를_더할_때와_시작할_때_알린다() {
        let tmp = crate::scratch::Scratch::new("레이블 권한 알림");
        let data = tmp.join("데이터 폴더");
        let repo = tmp.join("서비스 저장소").join("결제 서버");
        std::fs::create_dir_all(&data).unwrap();
        git_repo(&repo);
        let _plain = crate::plain_token::NoPrivileges::on();
        let me = format!(
            "{}\\{}",
            std::env::var("USERDOMAIN").unwrap(),
            std::env::var("USERNAME").unwrap()
        );
        let icacls = |d: &Path, args: &[&str]| {
            let out = std::process::Command::new("icacls")
                .arg(d)
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "icacls {}: {out:?}", d.display());
        };
        let modify = format!("{me}:(OI)(CI)M");
        let full = format!("{me}:(OI)(CI)F");
        icacls(&repo, &["/inheritance:r", "/grant:r", &modify]);
        let add = |s: &Sessions| match crate::cards::handle(
            &dendra_core::proto::Request::ServiceAdd {
                name: "결제".into(),
                repo: repo.to_str().unwrap().into(),
            },
            s,
        ) {
            dendra_core::proto::Response::Services { notices, .. } => notices,
            r => panic!("{r:?}"),
        };
        let backup = || Backup::new(std::env::temp_dir().join("dendra 시험 쓰지 않는 사본"));
        let fake = || {
            Box::new(FakeAdapter {
                spawn_delay: Duration::ZERO,
                state: Arc::new(FakeState::default()),
            })
        };
        let s = Sessions::new(Store::open_in_memory().unwrap(), fake(), backup())
            .with_data(data.clone());
        assert_eq!(add(&s), Vec::<String>::new());
        icacls(&data, &["/inheritance:r", "/grant:r", &modify]);
        let n = add(&s);
        assert!(
            n.len() == 1 && n[0].contains("WRITE_OWNER") && n[0].contains("명령 실행 없이"),
            "{n:?}"
        );
        let store = Store::open_in_memory().unwrap();
        store.set_service("결제", repo.to_str().unwrap()).unwrap();
        let s = Sessions::new(store, fake(), backup()).with_data(data.clone());
        assert!(
            s.notices().iter().any(|n| n.contains("WRITE_OWNER")),
            "{:?}",
            s.notices()
        );
        for d in [&data, &repo] {
            icacls(d, &["/grant", &full]);
        }
    }

    #[cfg(windows)]
    #[test]
    fn 카드_worktree의_보통_수준_턴은_끝나면_git_연결을_놓는다() {
        use dendra_core::isolate::{self, Level};
        use dendra_core::worktree;
        let tmp = crate::scratch::Scratch::new("git 연결 쥐는 턴");
        let repo = tmp.join("서비스 저장소");
        git_repo(&repo);
        let data = tmp.join("데이터 폴더");
        let wt = worktree::folder(&data.join(isolate::WORKTREES), "결제", 5, "시험 카드");
        worktree::ensure(
            &worktree::Target {
                repo: repo.clone(),
                path: wt.clone(),
                branch: "dendra/005-test".into(),
                base: "refs/heads/main".into(),
            },
            false,
        )
        .unwrap();
        let wt = paths::final_path(&wt).unwrap();
        let id = isolate::record_id(&wt, &repo).unwrap();
        let g = isolate::git_dirs(&repo, &id, &wt).unwrap();
        isolate::remember(&wt, g.clone());
        let relabel = |d: &Path, l: &str| {
            let out = std::process::Command::new("icacls")
                .arg(d)
                .args(["/setintegritylevel", l])
                .output()
                .unwrap();
            assert!(out.status.success(), "{out:?}");
        };
        relabel(&wt, "(OI)(CI)L");
        relabel(&g.admin, "(OI)(CI)L");
        let files = [wt.join(".git"), g.admin.join("commondir")];
        let all = |l: Level| files.iter().all(|f| isolate::label(f) == Some(l));
        assert!(all(Level::Low));

        let store = Store::open_in_memory().unwrap();
        let node = store
            .add_node(&NewNode {
                parent_id: None,
                kind: "card".into(),
                title: "가짜".into(),
            })
            .unwrap();
        store
            .attach_session(node.id, "claude", "S", wt.to_str().unwrap())
            .unwrap();
        let state = Arc::new(FakeState::default());
        let s = Arc::new(
            Sessions::new(
                store,
                Box::new(FakeAdapter {
                    spawn_delay: Duration::ZERO,
                    state: Arc::clone(&state),
                }),
                Backup::new(tmp.join("쓰지 않는 사본")),
            )
            .with_data(data.clone())
            .with_user_home(dendra_core::personal::scan::Home::at(&tmp.join("홈"))),
        );
        let stopped = |mid: &dyn Fn()| {
            state.hold_open.store(true, Ordering::SeqCst);
            state.opening.store(false, Ordering::SeqCst);
            let sender = {
                let s = Arc::clone(&s);
                std::thread::spawn(move || s.send(node.id, "안녕", &TurnOptions::default()))
            };
            let until = Instant::now() + Duration::from_secs(60);
            while !state.opening.load(Ordering::SeqCst) {
                assert!(
                    !sender.is_finished() && Instant::now() < until,
                    "open에 들어오지 않았다"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            mid();
            let stop = {
                let s = Arc::clone(&s);
                std::thread::spawn(move || s.stop(node.id))
            };
            while !s
                .runs()
                .get(&node.id)
                .is_some_and(|r| r.stop.load(Ordering::SeqCst))
            {
                assert!(Instant::now() < until, "stop 표시가 없다");
                std::thread::sleep(Duration::from_millis(5));
            }
            state.hold_open.store(false, Ordering::SeqCst);
            let _ = stop.join().unwrap();
            sender.join().unwrap().unwrap_err()
        };

        state.fail_open.store(true, Ordering::SeqCst);
        let e = s
            .send(node.id, "안녕", &TurnOptions::default())
            .unwrap_err();
        assert!(e.contains("가짜 띄우기 실패"), "{e}");
        assert!(all(Level::Low), "오류 뒤 되돌린다");
        state.fail_open.store(false, Ordering::SeqCst);
        stopped(&|| {
            assert!(all(Level::Medium));
            assert!(files.iter().all(|f| std::fs::remove_file(f).is_err()));
        });
        assert!(all(Level::Low), "취소 뒤 되돌린다");

        isolate::forget(&wt);
        relabel(&wt, "(OI)(CI)M");
        relabel(&files[0], "M");
        state.kill_fails.store(true, Ordering::SeqCst);
        let e = stopped(&|| {});
        assert!(e.contains(gate_kept_note()), "{e}");
        let e = isolate::WorktreeGate::global()
            .enter(&wt, isolate::Side::Low)
            .err()
            .unwrap();
        assert!(e.contains("Dendra를 다시 시작"), "{e}");
    }

    #[cfg(windows)]
    #[test]
    fn 카드_worktree가_정션으로_바뀌면_에이전트를_띄우지_않는다() {
        use dendra_core::isolate;
        let tmp = crate::scratch::Scratch::new("카드 폴더가 정션");
        let data = tmp.join("데이터 폴더");
        let wt = data
            .join(isolate::WORKTREES)
            .join("결제")
            .join("006-시험 카드");
        let evil = tmp.join("다른 폴더");
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::create_dir_all(&evil).unwrap();
        let wt = paths::final_path(&wt).unwrap();
        let store = Store::open_in_memory().unwrap();
        let add = |store: &Store| {
            store
                .add_node(&NewNode {
                    parent_id: None,
                    kind: "card".into(),
                    title: "가짜".into(),
                })
                .unwrap()
                .id
        };
        let (a, b) = (add(&store), add(&store));
        let state = Arc::new(FakeState::default());
        state.fail_open.store(true, Ordering::SeqCst);
        let s = Sessions::new(
            store,
            Box::new(FakeAdapter {
                spawn_delay: Duration::ZERO,
                state: Arc::clone(&state),
            }),
            Backup::new(tmp.join("쓰지 않는 사본")),
        )
        .with_data(data.clone())
        .with_user_home(dendra_core::personal::scan::Home::at(&tmp.join("홈")));
        let node = s.start(a, wt.to_str().unwrap()).unwrap();
        assert_eq!(node.cwd.as_deref(), wt.to_str());
        let send = || s.send(a, "안녕", &TurnOptions::default()).unwrap_err();
        let e = send();
        assert!(e.contains("가짜 띄우기 실패"), "{e}");
        assert!(state.opening.swap(false, Ordering::SeqCst));

        std::fs::remove_dir(&wt).unwrap();
        let out = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(&wt)
            .arg(&evil)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        let e = send();
        assert!(e.contains("링크(정션 등)로 바뀌어"), "{e}");
        assert!(!state.opening.load(Ordering::SeqCst), "띄우지 않아야 한다");
        let e = s.start(b, wt.to_str().unwrap()).unwrap_err();
        assert!(e.contains("링크(정션 등)로 바뀌어"), "{e}");
        assert!(s.store().get_node(b).unwrap().unwrap().cwd.is_none());
    }

    #[cfg(windows)]
    #[test]
    fn 다시_만든_저장소와_다시_시작은_기록_없이_끝까지_거둔다() {
        use dendra_core::isolate::{self, Level, Revoke};
        let tmp = crate::scratch::Scratch::new("거둔 기록 다시 만든 저장소");
        let a = tmp.join("서비스 저장소").join("결제 서버");
        git_repo(&a);
        let store = Store::open_in_memory().unwrap();
        store.set_service("결제", a.to_str().unwrap()).unwrap();
        let name = mark_setting(&isolate::mark_key(&a).unwrap());
        let revoke = |fresh: bool| {
            let t0 = Instant::now();
            loop {
                let (r, _) = revoke_service(
                    &a,
                    fresh,
                    |k| store.setting(k).ok().flatten(),
                    |k, v| store.set_setting(k, v),
                );
                if !matches!(r, Revoke::Deferred(_)) || t0.elapsed() > Duration::from_secs(60) {
                    return r;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        };
        let low = |d: &Path| {
            let ok = std::process::Command::new("icacls")
                .arg(d)
                .args(["/setintegritylevel", "(OI)(CI)L"])
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "icacls {}", d.display());
        };
        assert_eq!(revoke(false), Revoke::Nothing);
        let old = store.setting(&name).unwrap().unwrap();
        assert!(old.starts_with("clean "), "{old}");
        assert_eq!(revoke(false), Revoke::Nothing);

        std::fs::rename(a.join(".git"), tmp.join("치운 git")).unwrap();
        git_repo(&a);
        let info = a.join(".git").join("objects").join("info");
        low(&info);
        assert_eq!(isolate::label(&info), Some(Level::Low));
        assert!(matches!(revoke(false), Revoke::Done(_)));
        assert_eq!(isolate::label(&info), Some(Level::Medium));
        let new = store.setting(&name).unwrap().unwrap();
        assert!(new.starts_with("clean ") && new != old, "{new}");

        low(&info);
        assert_eq!(revoke(false), Revoke::Nothing);
        assert_eq!(isolate::label(&info), Some(Level::Low));
        let notices = revoke_shared_labels(&store);
        assert!(
            notices.len() == 1 && notices[0].contains("거뒀습니다"),
            "{notices:?}"
        );
        assert_eq!(isolate::label(&info), Some(Level::Medium));
        assert_eq!(store.setting(&name).unwrap().as_deref(), Some(new.as_str()));
        assert!(revoke_shared_labels(&store).is_empty());
    }

    #[test]
    fn 턴_끝_거두기는_못한_횟수에_따라_간격을_둔다() {
        use dendra_core::isolate::Revoke;
        let a = Path::new(r"C:\서비스 저장소\결제 서버");
        let b = Path::new(r"C:\서비스 저장소\주문 서버");
        let bad = || Revoke::Problem("못 거둠".into());
        let mut w = RevokeBackoff::default();
        let t0 = Instant::now();
        assert!(!w.waiting(a, t0));
        let mut at = t0;
        for minutes in [1u64, 2, 4, 8, 16, 32, 32, 32] {
            w.after(a, &bad(), at);
            let gap = Duration::from_secs(minutes * 60);
            assert!(w.waiting(a, at + gap - Duration::from_secs(1)), "{minutes}");
            assert!(!w.waiting(a, at + gap), "{minutes}");
            assert!(!w.waiting(b, at));
            at += gap;
        }
        for ok in [
            Revoke::Nothing,
            Revoke::Done("거둠".into()),
            Revoke::Deferred("미룸".into()),
        ] {
            w.after(a, &bad(), at);
            assert!(w.waiting(a, at));
            w.after(a, &ok, at);
            assert!(!w.waiting(a, at), "{ok:?}");
            w.after(a, &bad(), at);
            assert!(!w.waiting(a, at + Duration::from_secs(60)));
            w.after(a, &ok, at);
        }
    }

    #[test]
    fn 창_지켜보기는_같은_노드의_다음_턴을_건드리지_않는다() {
        let tmp = crate::scratch::Scratch::new("창 지켜보기 다음 턴");
        let s = Sessions::new(
            Store::open_in_memory().unwrap(),
            Box::new(dendra_core::adapter::claude::ClaudeAdapter),
            Backup::new(tmp.join("사본")),
        );
        let node = 4242;
        let run = || Run {
            control: None,
            tools: None,
            stop: Arc::new(AtomicBool::new(false)),
            via: Vec::new(),
            unattended: false,
            held: None,
            card_actions: Vec::new(),
            tree: None,
            closed: false,
            review: None,
            left: false,
            refused: Vec::new(),
            said: Default::default(),
            seq: run_seq(),
            asked: None,
        };
        let left = |s: &Sessions| s.runs().get(&node).map(|r| r.left);
        let closed = AtomicBool::new(true);
        let done = AtomicBool::new(false);
        std::thread::scope(|sc| {
            let w = sc.spawn(|| s.watch_window(node, &|| closed.load(Ordering::SeqCst), &done));
            std::thread::sleep(CLIENT_POLL * 2);
            assert!(!w.is_finished());
            s.runs().insert(node, run());
            let until = Instant::now() + Duration::from_secs(10);
            while left(&s) != Some(true) {
                assert!(Instant::now() < until, "제 턴을 표시하지 않았다");
                std::thread::sleep(Duration::from_millis(20));
            }
            {
                let mut runs = s.runs();
                runs.remove(&node);
                runs.insert(node, run());
            }
            let until = Instant::now() + Duration::from_secs(10);
            while !w.is_finished() {
                assert!(Instant::now() < until, "지켜보기가 끝나지 않았다");
                std::thread::sleep(Duration::from_millis(20));
            }
            std::thread::sleep(CLIENT_POLL * 2);
            assert_eq!(left(&s), Some(false), "다음 턴을 창이 닫힘으로 표시했다");
            done.store(true, Ordering::SeqCst);
        });
    }

    #[test]
    fn 시작할_때_worktree_쥐기는_함께_돈다() {
        let done = Mutex::new(Vec::new());
        let at = Instant::now();
        par_each((0..8).collect(), HOLD_THREADS, |i: i32| {
            std::thread::sleep(Duration::from_millis(400));
            done.lock().unwrap().push(i);
        });
        let took = at.elapsed();
        assert!(took < Duration::from_millis(400 * 4), "{took:?}");
        let mut got = done.into_inner().unwrap();
        got.sort();
        assert_eq!(got, (0..8).collect::<Vec<_>>());
        let count = Mutex::new(0);
        par_each((0..20).collect(), 3, |_: i32| *count.lock().unwrap() += 1);
        assert_eq!(*count.lock().unwrap(), 20);
        par_each(Vec::<i32>::new(), HOLD_THREADS, |_| unreachable!());
    }
}
