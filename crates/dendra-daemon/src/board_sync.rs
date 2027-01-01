use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use dendra_core::board::sync::{
    self as bs, CardSync, CommentView, Counters, Dropped, Flag, Op, Outcome, Presence,
    PresenceCard, SyncOp, SyncView, Working,
};
use dendra_core::board::{self, Board, Card, Change, NewCard};
use dendra_core::git::{self, Opts};
use dendra_core::proto::Response;
use dendra_core::store::{NewBoardOp, SETTING_KNOWLEDGE_REPO, Store};
use dendra_core::{t, t_in};

use crate::cards::board_lock;
use crate::session::{Sessions, os_user};

const KEY_ON: &str = "board_sync_on";
const KEY_BASE: &str = "board_sync_base";
const KEY_FLAGS: &str = "board_sync_flags";
const KEY_HEAD: &str = "board_sync_head";
const KEY_EVERY: &str = "board_sync_every";
const KEY_OWN: &str = "board_sync_own";
const KEY_SEEN: &str = "board_sync_seen_dropped";

const KIND_TOLD: &str = "told";
const TOAST_CHARS: usize = 200;
const NOTICES_SHOWN: u32 = 500;
const PRUNE_DAYS: u32 = 30;
const PRUNE_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_PRESENCE_PCS: usize = 100;
const MAX_PRESENCE_CARDS: usize = 100;

const NET_TIMEOUT: Duration = Duration::from_secs(60);
pub(crate) const NOW_WAIT: Duration = Duration::from_secs(10);
const RETRIES: usize = 5;
const PRIVATE_FRESH: Duration = Duration::from_secs(600);
const PRIVATE_FAIL_FRESH: Duration = Duration::from_secs(600);
const PRESENCE_EVERY: Duration = Duration::from_secs(600);
const PRESENCE_STALE_SECS: i64 = 30 * 60;
const BACKOFF: [u64; 4] = [30, 60, 120, 300];

#[derive(Default)]
struct State {
    company_noted: Option<PathBuf>,
    counters: Counters,
    synced_at: Option<String>,
    failing_since: Option<String>,
    fails: u32,
    error: Option<String>,
    auth_needed: bool,
    limited: bool,
    push_stopped: Option<String>,
    stopped: Option<String>,
    notices: Vec<String>,
    presence: BTreeMap<String, Presence>,
    presence_seen: HashMap<String, String>,
    private_ok: Option<(Instant, String)>,
    private_fail: Option<(Instant, String, String)>,
    presence_dirty: bool,
    presence_at: Option<Instant>,
    turn_since: HashMap<i64, String>,
    interval: u64,
    notice_total: u64,
    notice_shown: u64,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static KICK: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
static WINDOWS: AtomicUsize = AtomicUsize::new(0);
static ROUND: Mutex<()> = Mutex::new(());

fn state() -> MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut g = state();
    f(g.get_or_insert_with(State::default))
}

pub(crate) fn kick() {
    let (m, cv) = &KICK;
    *m.lock().unwrap_or_else(|e| e.into_inner()) = true;
    cv.notify_all();
}

pub(crate) struct Window;

impl Window {
    pub(crate) fn open() -> Window {
        if WINDOWS.fetch_add(1, Ordering::SeqCst) == 0 {
            kick();
        }
        Window
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        WINDOWS.fetch_sub(1, Ordering::SeqCst);
    }
}

fn windows_open() -> bool {
    WINDOWS.load(Ordering::SeqCst) > 0
}

// ------------------------------------------------------------------------------------------------

thread_local! {
    static TURN: Cell<Option<i64>> = const { Cell::new(None) };
    static LAST: RefCell<Vec<i64>> = const { RefCell::new(Vec::new()) };
}

pub(crate) struct TurnScope(Option<i64>);

impl TurnScope {
    pub(crate) fn enter(node: Option<i64>) -> TurnScope {
        TurnScope(TURN.with(|t| t.replace(node.or(t.get()))))
    }
}

impl Drop for TurnScope {
    fn drop(&mut self) {
        TURN.with(|t| t.set(self.0));
    }
}

pub(crate) fn take_last() -> Vec<i64> {
    LAST.with(|l| std::mem::take(&mut *l.borrow_mut()))
}

pub(crate) fn peek_last() -> Vec<i64> {
    LAST.with(|l| l.borrow().clone())
}

fn recorder(db: PathBuf, repo: String) -> board::Recorder {
    Arc::new(move |number: u32, op: &Op, ch: &Change| {
        let node = TURN.with(|t| t.get());
        let body = match serde_json::to_string(op) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("dndr daemon: {}", t!("바꾸기 줄을 적지 못했다: {e}", e = e));
                return;
            }
        };
        let who = op
            .who()
            .or_else(|| node.map(|n| format!("노드 {n}")))
            .unwrap_or_else(os_user);
        let r = Store::open(&db).and_then(|st| {
            let today = st.today()?;
            let id = st.add_board_op(&NewBoardOp {
                repo: &repo,
                card: number,
                kind: op.kind(),
                body: &body,
                who: &who,
                node,
                today: &today,
                state: if node.is_some() {
                    "turn_wait"
                } else {
                    "pending"
                },
            })?;
            st.set_board_op_commit(id, ch.commit.as_deref())?;
            if let Some(n) = own_node_of(op) {
                remember_own(&st, &repo, &[(n, number)]);
            }
            Ok(id)
        });
        match r {
            Ok(id) => LAST.with(|l| l.borrow_mut().push(id)),
            Err(e) => eprintln!("dndr daemon: {}", t!("바꾸기 줄을 적지 못했다: {e}", e = e)),
        }
        if node.is_none() {
            kick();
        }
    })
}

fn own_node_of(op: &Op) -> Option<i64> {
    match op {
        Op::Link { node, .. } => Some(*node),
        Op::Move { mv, .. } => mv.by.as_deref().and_then(board::own_node),
        _ => None,
    }
}

fn own_nodes(st: &Store, repo: &str) -> board::OwnNodes {
    let k = key(KEY_OWN, repo);
    if let Ok(Some(text)) = st.setting(&k) {
        return serde_json::from_str(&text).unwrap_or_default();
    }
    let mut own = board::OwnNodes::new();
    for o in st
        .board_ops(repo, &["pending", "turn_wait", "pushed", "dropped"])
        .unwrap_or_default()
    {
        if let Ok(op) = serde_json::from_str::<Op>(&o.body)
            && let Some(n) = own_node_of(&op)
        {
            own.entry(n).or_default().insert(o.card);
        }
    }
    if let Ok(text) = serde_json::to_string(&own) {
        let _ = st.set_setting(&k, &text);
    }
    own
}

fn prune_old(st: &Store, days: u32) -> Result<usize, String> {
    for repo in st.board_op_repos()? {
        let _ = own_nodes(st, &repo);
        if st.setting(&key(KEY_OWN, &repo))?.is_none() {
            return Ok(0);
        }
    }
    st.prune_board_ops(days)
}

fn remember_own(st: &Store, repo: &str, pairs: &[(i64, u32)]) {
    let mut own = own_nodes(st, repo);
    let before = own.clone();
    for (n, card) in pairs {
        own.entry(*n).or_default().insert(*card);
    }
    if own != before
        && let Ok(text) = serde_json::to_string(&own)
    {
        let _ = st.set_setting(&key(KEY_OWN, repo), &text);
    }
}

fn renumber_own(st: &Store, repo: &str, old: u32, new: u32) {
    let mut own = own_nodes(st, repo);
    let mut changed = false;
    for cards in own.values_mut() {
        if cards.remove(&old) {
            cards.insert(new);
            changed = true;
        }
    }
    if changed && let Ok(text) = serde_json::to_string(&own) {
        let _ = st.set_setting(&key(KEY_OWN, repo), &text);
    }
}

// ------------------------------------------------------------------------------------------------

fn key(head: &str, repo: &str) -> String {
    format!("{head}\u{1f}{repo}")
}

fn repo_mark(repo: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in repo.to_lowercase().bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")[..12].to_string()
}

fn pc_tag(data: &Path) -> Result<String, String> {
    let p = data.join("board-sync").join("pc");
    if let Ok(t) = std::fs::read_to_string(&p) {
        let t = t.trim();
        if board::is_pc_tag(t) {
            return Ok(t.to_string());
        }
    }
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default(),
    );
    h.write_u32(std::process::id());
    let tag = format!("{:016x}", h.finish())[..8].to_string();
    std::fs::create_dir_all(p.parent().unwrap_or(data)).map_err(|e| e.to_string())?;
    use std::io::Write;
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&p)
    {
        Ok(mut f) => {
            f.write_all(tag.as_bytes()).map_err(|e| e.to_string())?;
            return Ok(tag);
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.to_string()),
    }
    for _ in 0..50 {
        if let Ok(t) = std::fs::read_to_string(&p)
            && board::is_pc_tag(t.trim())
        {
            return Ok(t.trim().to_string());
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    std::fs::write(&p, &tag).map_err(|e| e.to_string())?;
    Ok(tag)
}

pub(crate) fn this_pc(sessions: &Sessions) -> Option<String> {
    pc_tag(sessions.data_dir()?).ok()
}

#[derive(Debug, Clone)]
pub(crate) struct Ctx {
    pub repo: PathBuf,
    pub repo_key: String,
    pub place: PathBuf,
    pub pc: String,
    pub db: PathBuf,
}

fn ctx_any(sessions: &Sessions) -> Option<Ctx> {
    let data = sessions.data_dir()?.to_path_buf();
    let repo = sessions
        .store()
        .setting(SETTING_KNOWLEDGE_REPO)
        .ok()
        .flatten()?;
    let pc = pc_tag(&data).ok()?;
    Some(Ctx {
        place: data.join("board-sync").join(repo_mark(&repo)),
        repo: PathBuf::from(&repo),
        repo_key: repo,
        pc,
        db: dendra_core::paths::db_path(&data),
    })
}

fn is_on(sessions: &Sessions, c: &Ctx) -> bool {
    sessions
        .store()
        .setting(&key(KEY_ON, &c.repo_key))
        .ok()
        .flatten()
        .as_deref()
        == Some("1")
}

pub(crate) fn ctx(sessions: &Sessions) -> Option<Ctx> {
    let c = ctx_any(sessions)?;
    (is_on(sessions, &c) && c.place.join(".git").is_dir()).then_some(c)
}

pub(crate) fn ctx_place(sessions: &Sessions) -> Option<Ctx> {
    let c = ctx_any(sessions)?;
    let set = sessions
        .store()
        .setting(&key(KEY_ON, &c.repo_key))
        .ok()
        .flatten()
        .is_some();
    (set && c.place.join(".git").is_dir()).then_some(c)
}

pub(crate) fn board(sessions: &Sessions) -> Option<Board> {
    let c = ctx_place(sessions)?;
    let own = own_nodes(&sessions.store(), &c.repo_key);
    Some(
        Board::synced(&c.repo, &c.place, &c.pc)
            .with_recorder(recorder(c.db.clone(), c.repo_key.clone()))
            .with_author(author_of(&c.repo))
            .with_own_nodes(own)
            .with_proofs(crate::cards::node_proofs(sessions, &c.repo)),
    )
}

fn keep_nodes(sessions: &Sessions, c: &Ctx) {
    let proofs = crate::cards::node_proofs(sessions, &c.repo);
    let local = Board::new(&c.repo)
        .with_pc(Some(c.pc.clone()))
        .with_proofs(proofs);
    let Ok((cards, _)) = local.list() else {
        return;
    };
    let mut pairs = Vec::new();
    for card in &cards {
        let mine = card
            .workers
            .iter()
            .filter_map(|w| board::own_node(w))
            .chain(card.node_label.as_deref().and_then(board::own_node))
            .chain(card.reviewers.iter().copied());
        for n in mine {
            if local
                .tags()
                .proved(n, card.number, &card.title, card.service.as_deref())
            {
                pairs.push((n, card.number));
            }
        }
    }
    remember_own(&sessions.store(), &c.repo_key, &pairs);
}

fn replay_board(c: &Ctx) -> Board {
    Board::synced(&c.repo, &c.place, &c.pc).with_author(author_of(&c.repo))
}

fn author_of(repo: &Path) -> board::AuthorName {
    let repo = repo.to_path_buf();
    let name = std::sync::OnceLock::new();
    Arc::new(move || {
        name.get_or_init(|| crate::who::person_name(&repo).unwrap_or_else(os_user))
            .clone()
    })
}

fn every(sessions: &Sessions) -> u64 {
    sessions
        .store()
        .setting(KEY_EVERY)
        .ok()
        .flatten()
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|s| (bs::MIN_EVERY..=bs::MAX_EVERY).contains(s))
        .unwrap_or(bs::EVERY_OPEN)
}

pub(crate) fn provisional(sessions: &Sessions, number: u32) -> bool {
    let Some(c) = ctx_place(sessions) else {
        return false;
    };
    sessions
        .store()
        .board_ops(&c.repo_key, &["pending", "turn_wait"])
        .map(|ops| {
            ops.iter()
                .any(|o| o.card == number && (o.kind == "create" || o.kind == "import"))
        })
        .unwrap_or(false)
}

pub(crate) fn refuse_provisional(sessions: &Sessions, number: u32) -> Result<(), String> {
    if provisional(sessions, number) {
        return Err(t!(
            "카드 {no}은(는) 아직 임시 번호입니다. 인터넷이 돌아와 회사 작업판에 올라가면 번호가 정해집니다. 그 뒤에 일을 맡길 수 있습니다.",
            no = format!("{number:03}")
        ));
    }
    Ok(())
}

// ------------------------------------------------------------------------------------------------
// git

fn net_env() -> Vec<(String, std::ffi::OsString)> {
    vec![
        ("GCM_INTERACTIVE".into(), "false".into()),
        ("GIT_TERMINAL_PROMPT".into(), "0".into()),
        ("GIT_ASKPASS".into(), "".into()),
        ("SSH_ASKPASS_REQUIRE".into(), "never".into()),
    ]
}

fn opts<'a>(timeout: Duration) -> Opts<'a> {
    Opts::new(timeout).env(net_env())
}

fn clean(text: &str) -> String {
    crate::hosting::hide_userinfo(text)
}

const MAX_TREE_LISTING: usize = 8 * 1024 * 1024;
const MAX_LIST: usize = 1024 * 1024;
const CHECK_COMMITS: usize = 200;

#[derive(Debug)]
enum Net {
    Auth(String),
    Limit(String),
    Other(String),
}

impl Net {
    fn text(&self) -> String {
        match self {
            Net::Auth(s) | Net::Limit(s) | Net::Other(s) => s.clone(),
        }
    }
}

fn classify(detail: &str) -> Net {
    let detail = clean(detail);
    let l = detail.to_ascii_lowercase();
    let d = detail.chars().take(400).collect::<String>();
    if l.contains("returned error: 429")
        || l.contains("http 429")
        || l.contains("rate limit")
        || l.contains("too many requests")
    {
        Net::Limit(d)
    } else if l.contains("authentication failed")
        || l.contains("could not read username")
        || l.contains("could not read password")
        || l.contains("terminal prompts disabled")
        || l.contains("permission denied")
        || l.contains("http 401")
        || l.contains("http 403")
        || l.contains("returned error: 403")
        || l.contains("returned error: 401")
    {
        Net::Auth(d)
    } else {
        Net::Other(d)
    }
}

fn unreachable_remote(n: Net) -> Net {
    match n {
        Net::Other(d) => Net::Other(t!(
            "회사 저장소에 닿지 않습니다. 인터넷 연결과 저장소 주소를 확인하십시오. 이 PC의 바꾸기는 남아 있고 연결되면 올립니다.\n자세히: {d}",
            d = d
        )),
        n => n,
    }
}

fn deadline_of(d: Option<Instant>) -> Instant {
    d.unwrap_or_else(|| Instant::now() + NET_TIMEOUT)
}

fn g(place: &Path, args: &[&str]) -> Result<String, String> {
    git::text(place, args, &opts(git::TIMEOUT)).map_err(|e| clean(&e))
}

fn g_ok(place: &Path, args: &[&str]) -> bool {
    matches!(git::run(place, args, &opts(git::TIMEOUT).read_only()), Ok(o) if o.success)
}

fn g_cap(place: &Path, args: &[&str], max: usize) -> Option<String> {
    match git::run(place, args, &opts(git::TIMEOUT).max_stdout(max)) {
        Ok(o) if o.success && !o.cut => Some(o.stdout_text()),
        _ => None,
    }
}

fn g_net(place: &Path, args: &[&str], deadline: Option<Instant>) -> Result<String, Net> {
    let o = Opts::until(deadline_of(deadline)).env(net_env());
    match git::run(place, args, &o) {
        Ok(out) if out.success => Ok(out.stdout_text()),
        Ok(out) => Err(classify(&out.detail())),
        Err(git::Fail::TimedOut { .. }) => Err(Net::Other(
            t!("회사 저장소가 제때 답하지 않았습니다.").to_string(),
        )),
        Err(git::Fail::Spawn(e)) => Err(Net::Other(clean(&e))),
    }
}

#[derive(Debug, Default)]
struct Remote {
    board: Option<String>,
    presence: HashMap<String, String>,
}

fn ls_remote(c: &Ctx, deadline: Option<Instant>) -> Result<Remote, Net> {
    with_state(|s| s.counters.ls_remote += 1);
    let out = g_net(
        &c.place,
        &[
            "ls-remote",
            "--heads",
            "origin",
            &format!("refs/heads/{}", bs::BRANCH),
            &format!("refs/heads/{}*", bs::PRESENCE_PREFIX),
        ],
        deadline,
    )?;
    let mut r = Remote::default();
    for line in out.lines() {
        let Some((hash, name)) = line.split_once('\t') else {
            continue;
        };
        let name = name.trim();
        if name == format!("refs/heads/{}", bs::BRANCH) {
            r.board = Some(hash.trim().to_string());
        } else if let Some(pc) = name.strip_prefix(&format!("refs/heads/{}", bs::PRESENCE_PREFIX))
            && board::is_pc_tag(pc)
        {
            r.presence.insert(pc.to_string(), hash.trim().to_string());
        }
    }
    if r.presence.len() > MAX_PRESENCE_PCS {
        cap_presence(&mut r.presence, &c.pc, &card_pcs(c), &presence_times(c));
    }
    Ok(r)
}

fn cap_presence(
    list: &mut HashMap<String, String>,
    me: &str,
    on_cards: &HashSet<String>,
    times: &HashMap<String, i64>,
) {
    let others = list.keys().filter(|k| k.as_str() != me).count();
    if others <= MAX_PRESENCE_PCS {
        return;
    }
    let mut keys: Vec<String> = list.keys().filter(|k| k.as_str() != me).cloned().collect();
    keys.sort_by(|a, b| {
        on_cards
            .contains(b)
            .cmp(&on_cards.contains(a))
            .then_with(|| {
                times
                    .get(b)
                    .copied()
                    .unwrap_or(i64::MIN)
                    .cmp(&times.get(a).copied().unwrap_or(i64::MIN))
            })
            .then_with(|| a.cmp(b))
    });
    for k in keys.into_iter().skip(MAX_PRESENCE_PCS) {
        list.remove(&k);
    }
    notice(t!(
        "회사 작업판의 작업 중 표시가 {n}개라 {max}개만 봅니다.",
        n = others,
        max = MAX_PRESENCE_PCS
    ));
}

fn fetch(c: &Ctx, refspecs: &[String], deadline: Option<Instant>) -> Result<(), Net> {
    with_state(|s| s.counters.fetch += 1);
    let mut args = vec!["fetch", "--quiet", "--no-tags", "origin"];
    args.extend(refspecs.iter().map(String::as_str));
    g_net(&c.place, &args, deadline).map(|_| ())
}

fn board_refspec() -> String {
    format!("+refs/heads/{b}:refs/remotes/origin/{b}", b = bs::BRANCH)
}

const REMOTE_BOARD: &str = "refs/remotes/origin/dendra/board";

fn vet(c: &Ctx, tip: &str) -> Result<(), String> {
    let problems = match g_cap(
        &c.place,
        &["ls-tree", "-r", "-l", "-z", "--full-tree", tip],
        MAX_TREE_LISTING,
    ) {
        Some(listing) => bs::vet_tree(&listing),
        None => vec![t!("작업판의 파일 목록을 읽지 못했습니다(너무 크거나 깨짐).").to_string()],
    };
    if problems.is_empty() {
        return Ok(());
    }
    let more = problems.len().saturating_sub(5);
    let mut list = problems.into_iter().take(5).collect::<Vec<_>>().join(" ");
    if more > 0 {
        list.push(' ');
        list.push_str(&t!("그 밖에 {n}개.", n = more));
    }
    let msg = t!(
        "회사 작업판의 새 판을 받지 않았습니다. 작업판에 둘 수 없는 것이 들어 있습니다: {list} 회사에서 그것을 지우면 다시 받습니다. 이 PC의 작업판과 바꾸기는 그대로 둡니다.",
        list = list
    );
    notice(msg.clone());
    Err(msg)
}

fn received_tip(c: &Ctx) -> Result<String, String> {
    rev(&c.place, REMOTE_BOARD).ok_or_else(|| t!("받은 회사 작업판을 읽지 못했습니다.").to_string())
}

fn rev(place: &Path, r: &str) -> Option<String> {
    g(
        place,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{r}^{{commit}}"),
        ],
    )
    .ok()
    .map(|s| s.trim().to_string())
    .filter(|s| !s.is_empty())
}

fn is_ancestor(place: &Path, a: &str, b: &str) -> bool {
    g_ok(place, &["merge-base", "--is-ancestor", a, b])
}

fn stamp() -> String {
    dendra_core::clock::utc_now()
        .chars()
        .filter(char::is_ascii_digit)
        .take(14)
        .collect()
}

fn knowledge_origin(c: &Ctx) -> Result<String, String> {
    let url = git::text(
        &c.repo,
        &["remote", "get-url", dendra_core::hosting::REMOTE],
        &opts(git::TIMEOUT).read_only(),
    )
    .map(|s| s.trim().to_string())
    .map_err(|_| {
        t!("지식 저장소에 회사 저장소(origin)가 없습니다. 먼저 회사 저장소에 이으십시오.")
            .to_string()
    })?;
    if crate::hosting::has_secret_userinfo(&url) {
        return Err(secret_refused(&url));
    }
    Ok(url)
}

fn secret_refused(url: &str) -> String {
    t!(
        "회사 저장소 주소({url})에 로그인 정보(토큰이나 비밀번호)가 들어 있어 작업판 자동 맞추기를 하지 않습니다. Dendra는 로그인 정보를 읽거나 보관하지 않습니다. 회사 저장소를 맡은 사람이 주소에서 로그인 정보를 뺀 뒤 다시 켜십시오.",
        url = clean(url)
    )
}

const COMPANY: &str = "dendra.company";

fn note_company(c: &Ctx) {
    if let Some(root) = company_of(&c.repo) {
        let _ = g(&c.place, &["config", COMPANY, &root]);
    }
}

pub(crate) fn company_of(repo: &Path) -> Option<String> {
    let roots = g(repo, &["rev-list", "--max-parents=0", "HEAD"]).ok()?;
    let root = roots.lines().last()?.trim();
    (!root.is_empty()).then(|| root.to_string())
}

fn note_company_once(c: &Ctx) {
    if with_state(|s| s.company_noted.as_deref() == Some(c.place.as_path())) {
        return;
    }
    if g(&c.place, &["config", "--get", COMPANY]).is_err() {
        let same = place_origin(c)
            .and_then(|have| {
                knowledge_origin(c).map(|url| crate::hosting::same_remote(&have, &url))
            })
            .unwrap_or(false);
        if !same {
            return;
        }
        note_company(c);
    }
    with_state(|s| s.company_noted = Some(c.place.clone()));
}

fn set_aside_other_company(sessions: &Sessions, c: &Ctx, url: &str) -> Result<(), String> {
    if !c.place.join(".git").is_dir() {
        return Ok(());
    }
    let Ok(have) = place_origin(c) else {
        return Ok(());
    };
    if crate::hosting::same_remote(&have, url) {
        return Ok(());
    }
    if let Ok(root) = g(&c.place, &["config", "--get", COMPANY])
        && rev(&c.repo, root.trim()).is_some()
    {
        return Ok(());
    }
    let _g = board_lock();
    let name = c.place.file_name().unwrap_or_default().to_string_lossy();
    let aside = c.place.with_file_name(format!("{name}-old-{}", stamp()));
    std::fs::rename(&c.place, &aside).map_err(|e| {
        t!(
            "앞 회사의 작업판을 옮겨 두지 못해 켜지 않았습니다: {e}",
            e = e
        )
    })?;
    let st = sessions.store();
    let why = t!("다른 회사 저장소의 작업판이라 올리지 않았습니다.");
    for o in st.board_ops(&c.repo_key, &["pending", "turn_wait"])? {
        st.set_board_op_state(o.id, "dropped", Some(why))?;
    }
    for k in [KEY_BASE, KEY_HEAD, KEY_FLAGS, KEY_OWN] {
        st.set_setting(&key(k, &c.repo_key), "")?;
    }
    drop(st);
    with_state(|s| {
        s.presence.clear();
        s.company_noted = None;
    });
    notice(t!(
        "연결한 회사 저장소가 바뀌어 앞 회사의 작업판을 따로 옮겨 두고 새로 시작했습니다: {path}",
        path = aside.display()
    ));
    Ok(())
}

fn init_place(c: &Ctx) -> Result<(), String> {
    let url = knowledge_origin(c)?;
    std::fs::create_dir_all(&c.place).map_err(|e| e.to_string())?;
    if !c.place.join(".git").is_dir() {
        g(&c.place, &["init", "--quiet"])?;
        g(
            &c.place,
            &[
                "symbolic-ref",
                "HEAD",
                &format!("refs/heads/{}", bs::BRANCH),
            ],
        )?;
    }
    let hooks = c.place.join(".git").join("dendra-no-hooks");
    std::fs::create_dir_all(&hooks).map_err(|e| e.to_string())?;
    let info = c.place.join(".git").join("info");
    std::fs::create_dir_all(&info).map_err(|e| e.to_string())?;
    std::fs::write(info.join("attributes"), PLACE_ATTRIBUTES).map_err(|e| e.to_string())?;
    let _ = g(&c.place, &["remote", "remove", "origin"]);
    g(&c.place, &["remote", "add", "origin", &url])?;
    let _ = g(&c.place, &["config", "--unset-all", "remote.origin.fetch"]);
    g(
        &c.place,
        &["config", "--add", "remote.origin.fetch", &board_refspec()],
    )?;
    g(
        &c.place,
        &[
            "config",
            "--add",
            "remote.origin.fetch",
            &format!(
                "+refs/heads/{p}*:refs/remotes/origin/{p}*",
                p = bs::PRESENCE_PREFIX
            ),
        ],
    )?;
    let hooks_s = hooks.to_string_lossy().into_owned();
    for (k, v) in [
        ("core.hooksPath", hooks_s.as_str()),
        ("commit.gpgsign", "false"),
        ("core.autocrlf", "false"),
        ("core.symlinks", "false"),
        ("core.protectNTFS", "true"),
        ("gc.auto", "0"),
    ] {
        g(&c.place, &["config", k, v])?;
    }
    let name = crate::who::person_name(&c.repo)
        .into_iter()
        .chain([os_user()])
        .map(|n| board::git_name(&n))
        .find(|n| !n.is_empty())
        .unwrap_or_else(|| "Dendra".into());
    let email = git::text_in(&c.repo, &["config", "user.email"])
        .map(|s| s.trim().to_string())
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "dendra@localhost".into());
    g(&c.place, &["config", "user.name", &name])?;
    g(&c.place, &["config", "user.email", &email])?;
    note_company(c);
    Ok(())
}

// ------------------------------------------------------------------------------------------------

const PLACE_ATTRIBUTES: &str = "* -filter -text -diff -merge -ident -working-tree-encoding\n";

#[derive(Debug, Default)]
pub(crate) struct Round {
    pub pushed: Vec<i64>,
    pub changed: bool,
}

pub(crate) fn round(sessions: &Sessions, deadline: Option<Instant>) -> Result<Round, String> {
    let _r = ROUND.lock().unwrap_or_else(|e| e.into_inner());
    let Some(c) = ctx(sessions) else {
        return Ok(Round::default());
    };
    with_state(|s| s.counters.rounds += 1);
    note_company_once(&c);
    if let Some(stop) = with_state(|s| s.stopped.clone()) {
        return Err(stop);
    }
    let result = round_inner(sessions, &c, deadline);
    if result.as_ref().is_ok_and(|r| r.changed) {
        sessions.notify_change();
    }
    match &result {
        Ok(_) => with_state(|s| {
            s.synced_at = Some(dendra_core::clock::utc_now());
            s.failing_since = None;
            s.fails = 0;
            s.error = None;
            s.auth_needed = false;
            s.limited = false;
        }),
        Err(n) => with_state(|s| {
            if s.failing_since.is_none() {
                s.failing_since = Some(dendra_core::clock::utc_now());
            }
            s.fails = s.fails.saturating_add(1);
            s.auth_needed = matches!(n, Net::Auth(_));
            s.limited = matches!(n, Net::Limit(_));
            s.error = Some(match n {
                Net::Auth(_) => {
                    t!("git 로그인이 필요합니다. 준비 점검에서 회사 저장소 로그인을 확인하십시오.")
                        .to_string()
                }
                Net::Limit(d) => t!("회사 저장소가 요청 한도를 알렸습니다: {d}", d = clean(d)),
                Net::Other(d) => clean(d),
            });
        }),
    }
    if (with_state(|s| s.presence_dirty) || presence_due(sessions))
        && may_push(sessions, &c).is_ok()
    {
        let _ = push_presence(sessions, &c, deadline);
    }
    result.map_err(|n| clean(&n.text()))
}

fn round_inner(sessions: &Sessions, c: &Ctx, deadline: Option<Instant>) -> Result<Round, Net> {
    crate::cards::retry_unrecorded(sessions);
    let mut out = Round::default();
    for attempt in 0..RETRIES {
        let remote = ls_remote(c, deadline).map_err(unreachable_remote)?;
        out.changed |= presence_from(c, &remote, deadline)?;
        let base = sessions
            .store()
            .setting(&key(KEY_BASE, &c.repo_key))
            .ok()
            .flatten()
            .filter(|s| !s.is_empty());
        let Some(tip) = remote.board.clone() else {
            if base.is_some() {
                let msg = t!(
                    "회사 작업판 갈래가 회사 저장소에서 없어져 자동 맞추기를 멈췄습니다. Dendra는 갈래를 다시 만들지 않습니다. 회사에 확인한 뒤 다시 켜십시오."
                )
                .to_string();
                with_state(|s| s.stopped = Some(msg.clone()));
                return Err(Net::Other(msg));
            }
            return Err(Net::Other(
                t!("회사 저장소에 작업판 갈래가 아직 없습니다. `dndr board sync on`으로 켜면 만듭니다.").to_string(),
            ));
        };
        let open = sessions
            .store()
            .board_ops(&c.repo_key, &["pending", "turn_wait"])
            .map_err(Net::Other)?;
        let pending = open.iter().filter(|o| o.state == "pending").count();
        let local_tip = rev(&c.place, REMOTE_BOARD);
        if base.as_deref() == Some(tip.as_str())
            && local_tip.as_deref() == Some(tip.as_str())
            && pending == 0
        {
            return Ok(out);
        }
        if local_tip.as_deref() != Some(tip.as_str()) {
            fetch(c, &[board_refspec()], deadline).map_err(unreachable_remote)?;
        }
        let tip = rev(&c.place, REMOTE_BOARD).unwrap_or(tip);
        vet(c, &tip).map_err(Net::Other)?;
        let lock = board_lock();
        out.changed = true;
        received(sessions, c, base.as_deref(), &tip);
        if let Some(b) = &base
            && rev(&c.place, b).is_some()
            && !is_ancestor(&c.place, b, &tip)
        {
            keep(
                c,
                t!("회사 작업판이 다시 쓰였습니다. 이 PC의 것은 남겨 두고 회사 것을 따릅니다."),
            )
            .map_err(Net::Other)?;
        }
        manual_check(sessions, c, &tip).map_err(Net::Other)?;
        g(&c.place, &["reset", "--quiet", "--hard", &tip]).map_err(Net::Other)?;
        g(&c.place, &["clean", "-fdq"]).map_err(Net::Other)?;
        let remote_commits: HashSet<String> =
            g(&c.place, &["rev-list", "--max-count=2000", REMOTE_BOARD])
                .unwrap_or_default()
                .lines()
                .map(str::to_string)
                .collect();
        let open = sessions
            .store()
            .board_ops(&c.repo_key, &["pending", "turn_wait"])
            .map_err(Net::Other)?;
        let (pushable, held, already) = split_ops(&open, &remote_commits);
        for id in &already {
            let _ = sessions.store().set_board_op_state(*id, "pushed", None);
        }
        let applied = match replay(sessions, c, &pushable, true) {
            Ok(ids) => ids,
            Err(e) => {
                if let Some(h) = rev(&c.place, "HEAD") {
                    let _ = sessions
                        .store()
                        .set_setting(&key(KEY_HEAD, &c.repo_key), &h);
                }
                set_base(sessions, c, &tip);
                return Err(Net::Other(e));
            }
        };
        let held: Vec<_> = held
            .iter()
            .filter_map(|o| sessions.store().board_op(o.id).ok().flatten())
            .collect();
        let target = rev(&c.place, "HEAD").unwrap_or_else(|| tip.clone());
        let _ = replay(sessions, c, &held, false);
        if let Some(h) = rev(&c.place, "HEAD") {
            let _ = sessions
                .store()
                .set_setting(&key(KEY_HEAD, &c.repo_key), &h);
        }
        drop(lock);
        if target == tip {
            mark_pushed(sessions, &applied);
            set_base(sessions, c, &tip);
            out.pushed.extend(applied);
            return Ok(out);
        }
        if let Err(e) = may_push(sessions, c) {
            set_base(sessions, c, &tip);
            return Err(Net::Other(e));
        }
        with_state(|s| s.counters.push += 1);
        let refspec = format!("{target}:refs/heads/{}", bs::BRANCH);
        match g_net(&c.place, &["push", "--quiet", "origin", &refspec], deadline) {
            Ok(_) => {
                let _ = g(&c.place, &["update-ref", REMOTE_BOARD, &target]);
                mark_pushed(sessions, &applied);
                set_base(sessions, c, &target);
                out.pushed.extend(applied);
                return Ok(out);
            }
            Err(Net::Other(d))
                if attempt + 1 < RETRIES
                    && (d.contains("rejected")
                        || d.contains("fetch first")
                        || d.contains("non-fast-forward")
                        || d.contains("stale info")) =>
            {
                continue;
            }
            Err(e) => {
                set_base(sessions, c, &tip);
                return Err(e);
            }
        }
    }
    Err(Net::Other(
        t!("회사 작업판에 올리지 못했습니다(다른 사람이 잇달아 올림). 뒤에서 다시 합니다.")
            .to_string(),
    ))
}

fn set_base(sessions: &Sessions, c: &Ctx, tip: &str) {
    let _ = sessions
        .store()
        .set_setting(&key(KEY_BASE, &c.repo_key), tip);
}

fn mark_pushed(sessions: &Sessions, ids: &[i64]) {
    let st = sessions.store();
    for id in ids {
        let _ = st.set_board_op_state(*id, "pushed", None);
    }
}

fn split_ops(
    open: &[dendra_core::store::BoardOp],
    remote: &HashSet<String>,
) -> (
    Vec<dendra_core::store::BoardOp>,
    Vec<dendra_core::store::BoardOp>,
    Vec<i64>,
) {
    let mut held_cards: HashSet<u32> = HashSet::new();
    let (mut push, mut held, mut already) = (Vec::new(), Vec::new(), Vec::new());
    for o in open {
        if o.state == "pending"
            && let Some(h) = o.commit_hash.as_deref().and_then(|h| h.split(' ').next())
            && remote.iter().any(|r| r.starts_with(h))
        {
            already.push(o.id);
            continue;
        }
        if o.state == "turn_wait" || held_cards.contains(&o.card) {
            held_cards.insert(o.card);
            held.push(o.clone());
        } else {
            push.push(o.clone());
        }
    }
    (push, held, already)
}

fn replay(
    sessions: &Sessions,
    c: &Ctx,
    ops: &[dendra_core::store::BoardOp],
    settle: bool,
) -> Result<Vec<i64>, String> {
    let b = replay_board(c);
    let mut done = Vec::new();
    let mut failed = None;
    let mut map: HashMap<u32, u32> = HashMap::new();
    let plan = plan_imports(sessions, c, &b, ops, settle);
    let mut moved: Vec<(u32, u32)> = Vec::new();
    let author = |n: u32| -> String {
        b.get(n)
            .ok()
            .and_then(|card| {
                g(
                    &c.place,
                    &["log", "-1", "--format=%an", REMOTE_BOARD, "--", &card.file],
                )
                .ok()
            })
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| t!("다른 사람").to_string())
    };
    for o in ops {
        let Ok(op) = serde_json::from_str::<Op>(&o.body) else {
            continue;
        };
        let number = *map.get(&o.card).unwrap_or(&o.card);
        let outcome = match &op {
            Op::Create { new, .. } => {
                match create_or_renumber(sessions, c, &b, o, new, number, settle, &mut map) {
                    Outcome::Dropped(msg) => Outcome::Dropped(op.keep_typed(msg)),
                    out => out,
                }
            }
            Op::Import { title, text } => match plan.get(&o.id) {
                Some(Import::Same) => Outcome::Same,
                Some(Import::Full(msg)) => Outcome::Dropped(msg.clone()),
                None => Outcome::Dropped(t!(
                    "이 PC에만 있던 카드 {no}을(를) 회사 작업판에 옮기지 못했습니다.",
                    no = format!("{:03}", o.card)
                )),
                Some(Import::At(target)) => {
                    let out = import_at(sessions, &b, o, title, text, *target, settle);
                    if settle && *target != o.card && matches!(out, Outcome::Applied(_)) {
                        moved.push((o.card, *target));
                    }
                    out
                }
            },
            _ => bs::apply(&b, number, &op, &o.today, &author),
        };
        if settle && number != o.card && !matches!(op, Op::Import { .. }) {
            let _ = sessions.store().set_board_op_body(o.id, number, &o.body);
        }
        if let Outcome::Applied(ch) | Outcome::Partial { change: ch, .. } = &outcome
            && let (None, Some(e)) = (&ch.commit, &ch.commit_error)
            && edited(c).unwrap_or(true)
        {
            failed = Some(e.clone());
            break;
        }
        match outcome {
            Outcome::Applied(ch) => {
                let _ = sessions
                    .store()
                    .set_board_op_commit(o.id, ch.commit.as_deref());
                done.push(o.id);
            }
            Outcome::Same => done.push(o.id),
            Outcome::Partial {
                change,
                message,
                rest,
            } => {
                let st = sessions.store();
                let _ = st.set_board_op_commit(o.id, change.commit.as_deref());
                done.push(o.id);
                if settle && let Ok(body) = serde_json::to_string(&rest) {
                    let _ = st.set_board_op_body(o.id, number, &body);
                    if let Ok(id) = st.add_board_op(&NewBoardOp {
                        repo: &o.repo,
                        card: number,
                        kind: &o.kind,
                        body: &o.body,
                        who: &o.who,
                        node: o.node,
                        today: &o.today,
                        state: "dropped",
                    }) {
                        let note = bs::plain_notice(&message);
                        let _ = st.set_board_op_state(id, "dropped", Some(&note));
                    }
                    eprintln!(
                        "dndr daemon: {}",
                        t!(
                            "작업판 바꾸기를 넣지 않았다(카드 {no}): {msg}",
                            no = format!("{number:03}"),
                            msg = message
                        )
                    );
                }
            }
            Outcome::Dropped(msg) if settle => {
                eprintln!(
                    "dndr daemon: {}",
                    t!(
                        "작업판 바꾸기를 넣지 않았다(카드 {no}): {msg}",
                        no = format!("{number:03}"),
                        msg = msg
                    )
                );
                let note = bs::plain_notice(&msg);
                let _ = sessions
                    .store()
                    .set_board_op_state(o.id, "dropped", Some(&note));
            }
            Outcome::Dropped(_) => {}
        }
    }
    if settle && !map.is_empty() {
        let refs: Vec<(u32, u32)> = map.iter().map(|(old, new)| (*old, *new)).collect();
        if let Err(e) = sessions.store().renumber_cards(&refs, &proposal_prefix(c)) {
            notice(t!(
                "옮겨 온 카드의 번호를 이 PC의 예약·넘기기·조건 제안에 고치지 못했습니다: {e}",
                e = e
            ));
        }
    }
    if !moved.is_empty() {
        let keep: HashSet<u32> = plan
            .iter()
            .filter_map(|(id, p)| match p {
                Import::At(n) if ops.iter().any(|o| o.id == *id && o.card == *n) => Some(*n),
                _ => None,
            })
            .collect();
        let refs: Vec<(u32, u32)> = moved
            .iter()
            .copied()
            .filter(|(old, _)| !keep.contains(old))
            .collect();
        if let Err(e) = sessions.store().renumber_cards(&refs, &proposal_prefix(c)) {
            notice(t!(
                "옮겨 온 카드의 번호를 이 PC의 예약·넘기기·조건 제안에 고치지 못했습니다: {e}",
                e = e
            ));
        }
        for (old, new) in &moved {
            notice(t!(
                "이 PC에만 있던 카드 {old}의 번호가 회사 작업판과 겹쳐 {new}(으)로 바꿨습니다.",
                old = format!("{old:03}"),
                new = format!("{new:03}")
            ));
        }
    }
    if let Some(e) = failed {
        let _ = g(&c.place, &["reset", "--quiet", "--hard", "HEAD"]);
        let _ = g(&c.place, &["clean", "-fdq"]);
        return Err(t!(
            "작업판 바꾸기를 커밋하지 못해 이번에는 맞추지 않았습니다. 다음에 다시 합니다: {e}",
            e = clean(&e)
        ));
    }
    Ok(done)
}

fn proposal_prefix(c: &Ctx) -> String {
    format!("card_proposal\u{1f}{}\u{1f}", c.repo_key)
}

enum Import {
    Same,
    At(u32),
    Full(String),
}

fn plan_imports(
    sessions: &Sessions,
    c: &Ctx,
    b: &Board,
    ops: &[dendra_core::store::BoardOp],
    settle: bool,
) -> HashMap<i64, Import> {
    let mut plan = HashMap::new();
    let imports: Vec<(&dendra_core::store::BoardOp, String, String)> = ops
        .iter()
        .filter_map(|o| match serde_json::from_str::<Op>(&o.body) {
            Ok(Op::Import { title, text }) => Some((o, title, text)),
            _ => None,
        })
        .collect();
    if imports.is_empty() {
        return plan;
    }
    let remote: HashSet<u32> = b.numbers().unwrap_or_default().into_iter().collect();
    let left = b.comment_numbers();
    let mut avoid: HashSet<u32> = remote.clone();
    avoid.extend(imports.iter().map(|(o, _, _)| o.card));
    if settle && let Ok(used) = sessions.store().card_numbers_in_use(&proposal_prefix(c)) {
        avoid.extend(used);
    }
    let mut taken: HashSet<u32> = HashSet::new();
    let mut next = board::top_number(avoid.iter().copied());
    for (o, title, text) in imports {
        let n = o.card;
        if same_card(c, b, n, title.as_str(), text.as_str()) {
            plan.insert(o.id, Import::Same);
            continue;
        }
        let target = if !remote.contains(&n) && !left.contains(&n) && !taken.contains(&n) {
            n
        } else {
            let used = |t: u32| avoid.contains(&t) || taken.contains(&t) || left.contains(&t);
            match board::free_above(next, used) {
                Ok(t) => {
                    next = t;
                    t
                }
                Err(e) => {
                    plan.insert(
                        o.id,
                        Import::Full(t!(
                            "이 PC에만 있던 카드 {no}을(를) 회사 작업판에 옮기지 못했습니다. 번호가 겹치는데 새 번호를 정할 수 없습니다: {e}",
                            no = format!("{n:03}"),
                            e = e
                        )),
                    );
                    continue;
                }
            }
        };
        taken.insert(target);
        plan.insert(o.id, Import::At(target));
    }
    plan
}

fn same_card(c: &Ctx, b: &Board, n: u32, title: &str, text: &str) -> bool {
    let Ok(card) = b.get(n) else {
        return false;
    };
    card.file == format!("{}/{}", board::CARDS_DIR, board::file_name(n, title))
        && std::fs::read_to_string(c.place.join(dendra_core::paths::native(&card.file)))
            .is_ok_and(|have| same_text(&have, text))
}

fn same_text(a: &str, b: &str) -> bool {
    a.replace("\r\n", "\n").trim_end() == b.replace("\r\n", "\n").trim_end()
}

#[allow(clippy::too_many_arguments)]
fn create_or_renumber(
    sessions: &Sessions,
    c: &Ctx,
    b: &Board,
    o: &dendra_core::store::BoardOp,
    new: &NewCard,
    number: u32,
    settle: bool,
    map: &mut HashMap<u32, u32>,
) -> Outcome {
    let used =
        b.numbers().unwrap_or_default().contains(&number) || b.comment_numbers().contains(&number);
    let target = if used {
        match b.next_free() {
            Ok(t) => t,
            Err(e) => return Outcome::Dropped(e),
        }
    } else {
        number
    };
    let ch = match b.create_at(new, &o.today, Some(target)) {
        Ok(ch) => ch,
        Err(e) => return Outcome::Dropped(e),
    };
    if target != number {
        map.insert(o.card, target);
        renumbered(sessions, c, b, o, number, target, settle);
        if settle {
            let body = serde_json::to_string(&Op::Create {
                new: new.clone(),
                number: target,
            })
            .unwrap_or_else(|_| o.body.clone());
            let st = sessions.store();
            let _ = st.set_board_op_body(o.id, target, &body);
            for later in st
                .board_ops(&c.repo_key, &["pending", "turn_wait"])
                .unwrap_or_default()
                .iter()
                .filter(|l| l.id > o.id && l.card == o.card)
            {
                let _ = st.set_board_op_body(later.id, target, &later.body);
            }
        }
    }
    Outcome::Applied(ch)
}

fn import_at(
    sessions: &Sessions,
    b: &Board,
    o: &dendra_core::store::BoardOp,
    title: &str,
    text: &str,
    target: u32,
    settle: bool,
) -> Outcome {
    let number = o.card;
    let note = (target != number).then(|| renumber_line(b, number, target));
    let ch = match b.import(target, title, text, note.as_deref(), &o.today) {
        Ok(ch) => ch,
        Err(e) => return Outcome::Dropped(e),
    };
    if target != number && settle {
        let body = serde_json::to_string(&Op::Import {
            title: title.to_string(),
            text: text.to_string(),
        })
        .unwrap_or_else(|_| o.body.clone());
        let _ = sessions.store().set_board_op_body(o.id, target, &body);
    }
    Outcome::Applied(ch)
}

fn renumber_line(b: &Board, old: u32, new: u32) -> String {
    t_in!(
        b.lang(),
        "번호가 겹쳐 {old} → {new}(으)로 바꿨다(다른 사람이 먼저 {old}을(를) 만들었다).",
        old = format!("{old:03}"),
        new = format!("{new:03}")
    )
}

fn renumbered(
    sessions: &Sessions,
    c: &Ctx,
    b: &Board,
    o: &dendra_core::store::BoardOp,
    old: u32,
    new: u32,
    settle: bool,
) {
    let line = renumber_line(b, old, new);
    let _ = b.note(new, &line, t_in!(b.lang(), "번호 바꿈"), &o.today);
    if settle {
        renumber_own(&sessions.store(), &c.repo_key, old, new);
        notice(t!(
            "번호가 겹쳐 카드 {old}을(를) {new}(으)로 바꿨습니다(다른 사람이 먼저 {old}을(를) 만들었습니다).",
            old = format!("{old:03}"),
            new = format!("{new:03}")
        ));
    }
}

fn notice(n: String) {
    let n = clean(&n);
    eprintln!("dndr daemon: {n}");
    with_state(|s| {
        if !s.notices.contains(&n) {
            s.notices.push(n);
            s.notice_total += 1;
        }
        let len = s.notices.len();
        if len > 20 {
            s.notices.drain(..len - 20);
        }
    });
}

fn edited(c: &Ctx) -> Result<bool, String> {
    g(&c.place, &["status", "--porcelain"])
        .map(|s| !s.trim().is_empty())
        .map_err(not_kept)
}

fn not_kept(e: String) -> String {
    t!(
        "작업판 자리에 손으로 고친 것이 있는지 확인하거나 남겨 두지 못해 이번에는 맞추지 않았습니다. 다음에 다시 맞춥니다: {e}",
        e = e
    )
}

fn keep(c: &Ctx, why: &str) -> Result<(), String> {
    let name = format!("{}{}", bs::KEPT_PREFIX, stamp());
    if edited(c)? {
        g(&c.place, &["add", "-A"]).map_err(not_kept)?;
        if !g_ok(&c.place, &["diff", "--cached", "--quiet"]) {
            g(
                &c.place,
                &["commit", "--quiet", "--no-verify", "-m", "dendra: kept"],
            )
            .map_err(not_kept)?;
        }
    }
    g(&c.place, &["branch", "-f", &name, "HEAD"]).map_err(not_kept)?;
    notice(format!("{why} ({name})"));
    Ok(())
}

fn hashes(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_string).collect()
}

fn manual_check(sessions: &Sessions, c: &Ctx, tip: &str) -> Result<(), String> {
    let dirty = edited(c)?;
    let mine: Vec<String> = sessions
        .store()
        .board_ops(&c.repo_key, &["pending", "turn_wait", "pushed", "dropped"])
        .unwrap_or_default()
        .into_iter()
        .filter_map(|o| o.commit_hash)
        .flat_map(|h| hashes(&h))
        .collect();
    let ahead: Vec<String> = match g(&c.place, &["rev-list", &format!("{tip}..HEAD")]) {
        Ok(list) => list.lines().map(str::to_string).collect(),
        Err(_) if rev(&c.place, "HEAD").is_none() => Vec::new(),
        Err(e) => return Err(not_kept(e)),
    };
    let replayed: HashSet<String> = sessions
        .store()
        .setting(&key(KEY_HEAD, &c.repo_key))
        .ok()
        .flatten()
        .filter(|h| rev(&c.place, h).is_some())
        .and_then(|h| g(&c.place, &["rev-list", &format!("{tip}..{h}")]).ok())
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect();
    let stray = ahead
        .iter()
        .any(|h| !replayed.contains(h) && !mine.iter().any(|m| h.starts_with(m.as_str())));
    if dirty || stray {
        keep(
            c,
            t!("작업판 자리에 Dendra가 하지 않은 고침이 있어 읽지 않고 남겨 두었습니다."),
        )?;
    }
    Ok(())
}

fn received(sessions: &Sessions, c: &Ctx, base: Option<&str>, tip: &str) {
    let range = match base {
        Some(b) if rev(&c.place, b).is_some() && is_ancestor(&c.place, b, tip) => {
            format!("{b}..{tip}")
        }
        _ => tip.to_string(),
    };
    let total = g(&c.place, &["rev-list", "--count", &range])
        .ok()
        .and_then(|s| s.trim().parse::<usize>().ok())
        .unwrap_or(0);
    if total > CHECK_COMMITS {
        notice(t!(
            "회사 작업판에서 커밋 {n}개를 한꺼번에 받아 마지막 {max}개만 규칙 밖 바꾸기를 검사했습니다. 그 앞의 {rest}개는 검사하지 않았습니다.",
            n = total,
            max = CHECK_COMMITS,
            rest = total - CHECK_COMMITS
        ));
    }
    let mine: Vec<String> = sessions
        .store()
        .board_ops(&c.repo_key, &["pending", "turn_wait", "pushed", "dropped"])
        .unwrap_or_default()
        .into_iter()
        .filter_map(|o| o.commit_hash)
        .flat_map(|h| hashes(&h))
        .collect();
    let list = g_cap(
        &c.place,
        &[
            "log",
            "--reverse",
            &format!("--max-count={CHECK_COMMITS}"),
            "--format=%H%x1f%h%x1f%P%x1f%an",
            &range,
        ],
        MAX_LIST,
    )
    .unwrap_or_default();
    let b = replay_board(c);
    let mut flags = load_flags(sessions, c);
    let mut changed = false;
    let wrote = base.map(|_| my_writing(sessions, c)).unwrap_or_default();
    let me = board::git_name(&author_of(&c.repo)());
    for line in list.lines() {
        let mut f = line.split('\u{1f}');
        let (Some(full), Some(short), Some(parents), Some(author)) =
            (f.next(), f.next(), f.next(), f.next())
        else {
            continue;
        };
        if mine.iter().any(|m| full.starts_with(m.as_str())) {
            continue;
        }
        let parents: Vec<&str> = parents.split_whitespace().collect();
        let merge = parents.len() > 1;
        let files = match parents.first() {
            Some(p) => g_cap(
                &c.place,
                &["diff-tree", "--no-commit-id", "-r", "--name-only", p, full],
                MAX_LIST,
            ),
            None => g_cap(
                &c.place,
                &[
                    "diff-tree",
                    "--no-commit-id",
                    "--root",
                    "-r",
                    "--name-only",
                    full,
                ],
                MAX_LIST,
            ),
        }
        .unwrap_or_default();
        let show = |spec: String| g_cap(&c.place, &["show", &spec], bs::MAX_BLOB as usize);
        let mut before_numbers: Option<Vec<u32>> = None;
        let mut found: Vec<(u32, Vec<String>)> = Vec::new();
        for path in files
            .lines()
            .filter(|p| p.starts_with(&format!("{}/", board::CARDS_DIR)) && p.ends_with(".md"))
        {
            let name = path.rsplit('/').next().unwrap_or_default();
            let Some(n) = board::number_of(name) else {
                continue;
            };
            let Some(after) = show(format!("{full}:{path}")) else {
                continue;
            };
            let before = parents.first().and_then(|p| show(format!("{p}:{path}")));
            let after = b.parse_card(n, path, &after);
            let before = before.map(|t| b.parse_card(n, path, &t));
            if let (Some(before), Some(mine)) = (&before, wrote.get(&n))
                && board::git_name(author) != me
            {
                for msg in bs::overwritten(before, &after, mine, author) {
                    tell(sessions, c, n, &msg);
                }
            }
            let mut reasons = bs::check_received(before.as_ref(), &after, author);
            if before.is_none() {
                let nums = before_numbers
                    .get_or_insert_with(|| card_numbers_at(&c.place, parents.first().copied()));
                reasons.extend(bs::jump_reason(nums, n));
            }
            found.push((n, reasons));
        }
        for path in files
            .lines()
            .filter(|p| p.starts_with(&format!("{}/", board::COMMENTS_DIR)) && p.ends_with(".md"))
        {
            let Some(n) = path
                .strip_prefix(&format!("{}/", board::COMMENTS_DIR))
                .and_then(|r| r.split_once('/'))
                .and_then(|(num, _)| num.parse::<u32>().ok())
            else {
                continue;
            };
            let after = show(format!("{full}:{path}")).map(|t| board::parse_comment(path, &t));
            let before = parents
                .first()
                .and_then(|p| show(format!("{p}:{path}")))
                .map(|t| board::parse_comment(path, &t));
            found.push((
                n,
                bs::check_comment(before.as_ref(), after.as_ref(), author),
            ));
        }
        for (n, mut reasons) in found {
            if merge {
                reasons.push(
                    t!("갈래를 합친 커밋(merge)으로 바꿨습니다. Dendra는 합친 커밋을 만들지 않습니다.")
                        .to_string(),
                );
            }
            if !reasons.is_empty() {
                let list = flags.entry(n).or_default();
                match list.iter_mut().find(|x| x.commit == short) {
                    Some(f) => {
                        for r in reasons {
                            if !f.reasons.contains(&r) {
                                f.reasons.push(r);
                                changed = true;
                            }
                        }
                    }
                    None => {
                        list.push(Flag {
                            commit: short.to_string(),
                            author: board::plain_name(author),
                            reasons,
                        });
                        changed = true;
                    }
                }
            }
        }
    }
    if changed && let Ok(text) = serde_json::to_string(&flags) {
        let _ = sessions
            .store()
            .set_setting(&key(KEY_FLAGS, &c.repo_key), &text);
    }
}

fn my_writing(sessions: &Sessions, c: &Ctx) -> HashMap<u32, bs::Mine> {
    let mut out: HashMap<u32, bs::Mine> = HashMap::new();
    for o in sessions
        .store()
        .board_ops(&c.repo_key, &["pending", "turn_wait", "pushed"])
        .unwrap_or_default()
    {
        if let Ok(op) = serde_json::from_str::<Op>(&o.body) {
            out.entry(o.card).or_default().add(&op);
        }
    }
    out
}

fn tell(sessions: &Sessions, c: &Ctx, card: u32, msg: &str) {
    let note = bs::plain_notice(msg);
    let st = sessions.store();
    let known = st
        .dropped_board_ops(&c.repo_key, NOTICES_SHOWN)
        .unwrap_or_default()
        .iter()
        .any(|o| o.kind == KIND_TOLD && o.card == card && o.note.as_deref() == Some(&note));
    if known {
        return;
    }
    let today = st.today().unwrap_or_default();
    let added = st.add_board_op(&NewBoardOp {
        repo: &c.repo_key,
        card,
        kind: KIND_TOLD,
        body: "{}",
        who: "",
        node: None,
        today: &today,
        state: "dropped",
    });
    match added {
        Ok(id) => {
            let _ = st.set_board_op_state(id, "dropped", Some(&note));
        }
        Err(e) => eprintln!("dndr daemon: {}", t!("바꾸기 줄을 적지 못했다: {e}", e = e)),
    }
}

fn card_numbers_at(place: &Path, rev: Option<&str>) -> Vec<u32> {
    let Some(rev) = rev else {
        return Vec::new();
    };
    g_cap(
        place,
        &[
            "ls-tree",
            "--name-only",
            rev,
            &format!("{}/", board::CARDS_DIR),
        ],
        MAX_LIST,
    )
    .unwrap_or_default()
    .lines()
    .filter_map(|l| board::number_of(l.rsplit('/').next().unwrap_or_default()))
    .collect()
}

fn load_flags(sessions: &Sessions, c: &Ctx) -> BTreeMap<u32, Vec<Flag>> {
    sessions
        .store()
        .setting(&key(KEY_FLAGS, &c.repo_key))
        .ok()
        .flatten()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn place_origin(c: &Ctx) -> Result<String, String> {
    g(&c.place, &["remote", "get-url", "origin"]).map(|s| s.trim().to_string())
}

fn push_goes_to(c: &Ctx, origin: &str) -> Result<(), String> {
    let urls = g(
        &c.place,
        &["remote", "get-url", "--push", "--all", "origin"],
    )?;
    for url in urls.lines().map(str::trim).filter(|u| !u.is_empty()) {
        if crate::hosting::has_secret_userinfo(url) {
            return Err(secret_refused(url));
        }
        if !crate::hosting::same_remote(url, origin) {
            return Err(t!(
                "이 PC의 git 설정 때문에 작업판이 회사 저장소({origin})가 아닌 곳({url})에 올라가게 되어 있어 올리지 않았습니다. git 설정의 pushInsteadOf나 pushurl을 확인하십시오.",
                origin = clean(origin),
                url = clean(url)
            ));
        }
    }
    Ok(())
}

fn private_ok(sessions: &Sessions, c: &Ctx) -> Result<(), String> {
    let origin = place_origin(c)?;
    if crate::hosting::has_secret_userinfo(&origin) {
        with_state(|s| {
            s.private_ok = None;
            s.private_fail = None;
        });
        return Err(secret_refused(&origin));
    }
    push_goes_to(c, &origin)?;
    if let Some(memo) = with_state(|s| remembered(s, &origin, Instant::now())) {
        return memo;
    }
    let checked = crate::hosting::check_private(sessions, &c.repo).and_then(|url| {
        if crate::hosting::same_remote(&url, &origin) {
            Ok(())
        } else {
            Err(t!(
                "작업판 자리의 원격({origin})이 회사 저장소의 주소({url})와 다릅니다. `dndr board sync on`으로 다시 켜면 맞춥니다.",
                origin = clean(&origin),
                url = clean(&url)
            ))
        }
    });
    match checked {
        Ok(()) => {
            with_state(|s| {
                s.private_ok = Some((Instant::now(), origin));
                s.private_fail = None;
            });
            Ok(())
        }
        Err(e) => {
            let e = t!(
                "회사 저장소가 비공개인지 확인하지 못해(또는 공개라서) 작업판을 올리지 않았습니다. 받기는 계속합니다: {e}",
                e = clean(&e)
            );
            with_state(|s| {
                s.private_ok = None;
                s.private_fail = Some((Instant::now(), origin, e.clone()));
            });
            Err(e)
        }
    }
}

fn remembered(s: &State, origin: &str, now: Instant) -> Option<Result<(), String>> {
    let fresh = |t: &Instant, keep: Duration| now.saturating_duration_since(*t) < keep;
    if let Some((t, u)) = &s.private_ok
        && u == origin
        && fresh(t, PRIVATE_FRESH)
    {
        return Some(Ok(()));
    }
    if let Some((t, u, e)) = &s.private_fail
        && u == origin
        && fresh(t, PRIVATE_FAIL_FRESH)
    {
        return Some(Err(e.clone()));
    }
    None
}

fn may_push(sessions: &Sessions, c: &Ctx) -> Result<(), String> {
    match private_ok(sessions, c) {
        Ok(()) => {
            with_state(|s| s.push_stopped = None);
            Ok(())
        }
        Err(e) => {
            with_state(|s| s.push_stopped = Some(e.clone()));
            Err(e)
        }
    }
}

// ------------------------------------------------------------------------------------------------

pub(crate) fn turn_started(node: i64) {
    with_state(|s| {
        s.turn_since
            .entry(node)
            .or_insert_with(dendra_core::clock::utc_now);
        s.presence_dirty = true;
    });
    kick();
}

pub(crate) fn turn_ended(sessions: &Sessions, node: i64) {
    let _ = sessions.store().release_turn_ops(node);
    with_state(|s| {
        s.turn_since.remove(&node);
        s.presence_dirty = true;
    });
    kick();
}

fn presence_due(sessions: &Sessions) -> bool {
    !sessions.running_nodes().is_empty()
        && with_state(|s| s.presence_at.is_none_or(|t| t.elapsed() >= PRESENCE_EVERY))
}

fn my_presence(sessions: &Sessions, c: &Ctx) -> Presence {
    let since = with_state(|s| s.turn_since.clone());
    let mut cards: Vec<PresenceCard> = Vec::new();
    for node in sessions.running_nodes() {
        let at = since
            .get(&node)
            .cloned()
            .unwrap_or_else(dendra_core::clock::utc_now);
        let (works, reviews) = crate::cards::roles_of(sessions, node);
        for (n, _) in works {
            if !cards.iter().any(|x| x.card == n && x.kind == "work") {
                cards.push(PresenceCard {
                    card: n,
                    kind: "work".into(),
                    since: at.clone(),
                });
            }
        }
        for (n, _) in reviews {
            if !cards.iter().any(|x| x.card == n && x.kind == "review") {
                cards.push(PresenceCard {
                    card: n,
                    kind: "review".into(),
                    since: at.clone(),
                });
            }
        }
    }
    Presence {
        name: crate::who::person_name(&c.repo).unwrap_or_else(os_user),
        pc: c.pc.clone(),
        cards,
        at: dendra_core::clock::utc_now(),
    }
}

fn push_presence(sessions: &Sessions, c: &Ctx, deadline: Option<Instant>) -> Result<(), String> {
    may_push(sessions, c)?;
    let p = my_presence(sessions, c);
    let text = serde_json::to_string_pretty(&p).map_err(|e| e.to_string())?;
    let o = opts(git::TIMEOUT).stdin(text.into_bytes());
    let blob = git::text(&c.place, &["hash-object", "-w", "--stdin"], &o)?;
    let tree_in = format!("100644 blob {}\t{}\n", blob.trim(), bs::PRESENCE_FILE);
    let tree = git::text(
        &c.place,
        &["mktree"],
        &opts(git::TIMEOUT).stdin(tree_in.into_bytes()),
    )?;
    let commit = g(
        &c.place,
        &["commit-tree", tree.trim(), "-m", "dendra: presence"],
    )?;
    let commit = commit.trim().to_string();
    let refspec = format!("+{commit}:refs/heads/{}{}", bs::PRESENCE_PREFIX, c.pc);
    with_state(|s| s.counters.push += 1);
    g_net(&c.place, &["push", "--quiet", "origin", &refspec], deadline).map_err(|e| e.text())?;
    with_state(|s| {
        s.presence_dirty = false;
        s.presence_at = Some(Instant::now());
        s.presence_seen.insert(c.pc.clone(), commit.clone());
        s.presence.insert(c.pc.clone(), p);
    });
    Ok(())
}

fn presence_from(c: &Ctx, remote: &Remote, deadline: Option<Instant>) -> Result<bool, Net> {
    let seen = with_state(|s| s.presence_seen.clone());
    let changed: Vec<String> = remote
        .presence
        .iter()
        .filter(|(pc, h)| seen.get(*pc) != Some(*h))
        .map(|(pc, _)| pc.clone())
        .collect();
    if !changed.is_empty() {
        let specs: Vec<String> = changed
            .iter()
            .map(|pc| {
                format!(
                    "+refs/heads/{p}{pc}:refs/remotes/origin/{p}{pc}",
                    p = bs::PRESENCE_PREFIX
                )
            })
            .collect();
        fetch(c, &specs, deadline)?;
        for pc in &changed {
            let text = g_cap(
                &c.place,
                &[
                    "show",
                    &format!(
                        "refs/remotes/origin/{}{pc}:{}",
                        bs::PRESENCE_PREFIX,
                        bs::PRESENCE_FILE
                    ),
                ],
                bs::MAX_PRESENCE,
            )
            .unwrap_or_default();
            let p: Option<Presence> = serde_json::from_str(&text).ok();
            with_state(|s| {
                match p {
                    Some(mut p) => {
                        p.pc = pc.clone();
                        p.name = board::plain_name(&p.name);
                        p.cards.truncate(MAX_PRESENCE_CARDS);
                        s.presence.insert(pc.clone(), p);
                    }
                    None => {
                        s.presence.remove(pc);
                    }
                }
                if let Some(h) = remote.presence.get(pc) {
                    s.presence_seen.insert(pc.clone(), h.clone());
                }
            });
        }
    }
    let gone = with_state(|s| {
        let before = s.presence.len();
        s.presence
            .retain(|pc, _| remote.presence.contains_key(pc) || *pc == c.pc);
        before != s.presence.len()
    });
    Ok(!changed.is_empty() || gone)
}

// ------------------------------------------------------------------------------------------------

pub(crate) fn defer_done(sessions: &Sessions, ids: &[i64]) {
    let st = sessions.store();
    for id in ids {
        if let Ok(Some(o)) = st.board_op(*id)
            && (o.kind == "move" || o.kind == "finish")
        {
            let _ = st.set_board_op_after_done(*id, true);
        }
    }
}

pub(crate) fn run_after_done(sessions: &Sessions) -> Vec<String> {
    let Some(c) = ctx(sessions) else {
        return Vec::new();
    };
    let ops = sessions
        .store()
        .board_ops(&c.repo_key, &["pushed", "dropped"])
        .unwrap_or_default();
    let mut notices = Vec::new();
    for o in ops.into_iter().filter(|o| o.after_done) {
        let _ = sessions.store().set_board_op_after_done(o.id, false);
        if o.state != "pushed" {
            continue;
        }
        let (by, agent) = match serde_json::from_str::<Op>(&o.body) {
            Ok(Op::Move { mv, agent, .. }) => (mv.by, agent),
            Ok(Op::Finish { by, .. }) => (Some(by), None),
            _ => continue,
        };
        let who = by.unwrap_or_else(os_user);
        crate::cards::after_done_synced(sessions, o.card, agent, &who, &mut notices);
    }
    for n in &notices {
        eprintln!("dndr daemon: {n}");
    }
    notices
}

// ------------------------------------------------------------------------------------------------

pub(crate) fn after_request(sessions: &Sessions) -> Vec<String> {
    let Some(c) = ctx(sessions) else {
        return Vec::new();
    };
    let pending = sessions
        .store()
        .board_ops(&c.repo_key, &["pending"])
        .map(|o| !o.is_empty())
        .unwrap_or(false);
    let after = sessions
        .store()
        .board_ops(&c.repo_key, &["pushed"])
        .map(|o| o.iter().any(|o| o.after_done))
        .unwrap_or(false);
    if !pending && !after {
        return Vec::new();
    }
    let mut out = Vec::new();
    if let Err(e) = round(sessions, Some(Instant::now() + NOW_WAIT)) {
        out.push(t!(
            "회사 작업판에 아직 올리지 못했습니다. 바꾸기는 이 PC에 있고 연결되면 올립니다: {e}",
            e = e
        ));
    }
    out.extend(run_after_done(sessions));
    out
}

pub(crate) fn settle_create(sessions: &Sessions, change: &mut Change, ids: &[i64]) -> bool {
    let notices = after_request(sessions);
    let st_ops: Vec<_> = {
        let st = sessions.store();
        ids.iter()
            .filter_map(|id| st.board_op(*id).ok().flatten())
            .collect()
    };
    let Some(op) = st_ops.iter().find(|o| o.kind == "create") else {
        return false;
    };
    if op.state != "dropped"
        && let Some(b) = board(sessions)
        && let Ok(card) = b.get(op.card)
    {
        change.cards = vec![card];
    }
    let pushed = op.state == "pushed";
    if !pushed {
        change.notices.push(t!(
            "카드 {no}은(는) 임시 번호입니다. 회사 작업판에 올라가면 번호가 정해지고, 겹치면 바뀝니다. 그 전에는 세션, 검토 세션, 예약, 넘기기를 맡길 수 없습니다.",
            no = format!("{:03}", op.card)
        ));
        change.notices.extend(notices);
    }
    pushed
}

// ------------------------------------------------------------------------------------------------

pub(crate) fn fill(sessions: &Sessions, cards: &mut [Card], comments: bool) {
    let Some(c) = ctx_place(sessions) else {
        return;
    };
    let ops = sessions
        .store()
        .board_ops(&c.repo_key, &["pending", "turn_wait"])
        .unwrap_or_default();
    let dropped = sessions
        .store()
        .dropped_board_ops(&c.repo_key, NOTICES_SHOWN)
        .unwrap_or_default();
    let flags = load_flags(sessions, &c);
    let (presence, synced_at) = with_state(|s| (s.presence.clone(), s.synced_at.clone()));
    let now = dendra_core::clock::parse_utc(&dendra_core::clock::utc_now()).unwrap_or_default();
    let b = replay_board(&c);
    for card in cards.iter_mut() {
        let n = card.number;
        card.assignee = card.assignee.as_deref().map(board::plain_name);
        card.requester = card.requester.as_deref().map(board::plain_name);
        let mine: Vec<_> = ops.iter().filter(|o| o.card == n).collect();
        let mut working = Vec::new();
        for p in presence.values() {
            for pc in p.cards.iter().filter(|x| x.card == n) {
                let at = dendra_core::clock::parse_utc(&p.at).unwrap_or(now);
                working.push(Working {
                    name: p.name.clone(),
                    pc: p.pc.clone(),
                    kind: pc.kind.clone(),
                    since: pc.since.clone(),
                    stale: now - at > PRESENCE_STALE_SECS,
                    mine: p.pc == c.pc,
                });
            }
        }
        let comment_list = if comments {
            b.comments(n)
                .into_iter()
                .map(|cm| {
                    let pending = mine.iter().any(|o| {
                        matches!(serde_json::from_str::<Op>(&o.body),
                            Ok(Op::Comment { stamp, author, .. }) if stamp == cm.at && author == cm.author)
                    });
                    CommentView {
                        comment: board::Comment {
                            author: board::plain_name(&cm.author),
                            ..cm
                        },
                        pending,
                    }
                })
                .collect()
        } else {
            Vec::new()
        };
        card.sync = Some(CardSync {
            pending: !mine.is_empty(),
            provisional: mine
                .iter()
                .any(|o| o.kind == "create" || o.kind == "import"),
            working,
            flags: flags
                .get(&n)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(|f| Flag {
                    author: board::plain_name(&f.author),
                    ..f
                })
                .collect(),
            comments: comment_list,
            dropped: dropped
                .iter()
                .filter(|o| o.card == n)
                .filter_map(|o| {
                    Some(bs::CardNotice {
                        message: o.note.clone()?,
                        told: o.kind == KIND_TOLD,
                        draft: serde_json::from_str::<Op>(&o.body)
                            .ok()
                            .and_then(|op| op.draft()),
                    })
                })
                .collect(),
            synced_at: synced_at.clone(),
        });
    }
}

// ------------------------------------------------------------------------------------------------

pub(crate) fn handle(sessions: &Sessions, op: &SyncOp) -> Response {
    let r = (|| -> Result<Vec<String>, String> {
        match op {
            SyncOp::Status | SyncOp::Watch => Ok(Vec::new()),
            SyncOp::Now => {
                with_state(|s| {
                    s.stopped = None;
                    s.private_ok = None;
                    s.private_fail = None;
                });
                if ctx(sessions).is_none() {
                    return Err(t!(
                        "작업판 자동 맞추기가 꺼져 있습니다. `dndr board sync on`으로 켜십시오."
                    )
                    .to_string());
                }
                round(sessions, Some(Instant::now() + NET_TIMEOUT)).map(|_| Vec::new())
            }
            SyncOp::On { every: e } => {
                if let Some(e) = e {
                    if *e < bs::MIN_EVERY {
                        return Err(t!(
                            "주기는 {min}초보다 짧게 할 수 없습니다.",
                            min = bs::MIN_EVERY
                        ));
                    }
                    if *e > bs::MAX_EVERY {
                        return Err(t!(
                            "주기는 {max}초보다 길게 할 수 없습니다.",
                            max = bs::MAX_EVERY
                        ));
                    }
                    sessions.store().set_setting(KEY_EVERY, &e.to_string())?;
                }
                let mut done = Vec::new();
                enable(sessions, &mut done)?;
                Ok(done)
            }
            SyncOp::Off => {
                let c = ctx_any(sessions).ok_or_else(dendra_core::hosting::words::no_repo)?;
                sessions
                    .store()
                    .set_setting(&key(KEY_ON, &c.repo_key), "0")?;
                Ok(vec![t!("작업판 자동 맞추기를 껐습니다. 바꾸기는 이 PC에 쌓였다가 다시 켜면 올라갑니다.").to_string()])
            }
        }
    })();
    match r {
        Ok(mut done) => {
            let mut v = view(sessions);
            if matches!(op, SyncOp::Watch) {
                v.alerts = alerts(sessions);
            }
            done.append(&mut v.notices);
            v.notices = done;
            Response::BoardSync { view: Box::new(v) }
        }
        Err(message) => Response::Error { message },
    }
}

fn alerts(sessions: &Sessions) -> Vec<String> {
    let mut out = with_state(|s| {
        let fresh = (s.notice_total - s.notice_shown).min(s.notices.len() as u64) as usize;
        s.notice_shown = s.notice_total;
        s.notices[s.notices.len() - fresh..].to_vec()
    });
    let Some(c) = ctx_any(sessions) else {
        return out;
    };
    let st = sessions.store();
    let k = key(KEY_SEEN, &c.repo_key);
    let seen: Option<i64> = st.setting(&k).ok().flatten().and_then(|v| v.parse().ok());
    let list = st
        .dropped_board_ops(&c.repo_key, NOTICES_SHOWN)
        .unwrap_or_default();
    let top = list.first().map_or(0, |o| o.id);
    if let Some(seen) = seen {
        for o in list.iter().rev().filter(|o| o.id > seen) {
            let note = o.note.clone().unwrap_or_default();
            let n = format!("{:03}", o.card);
            out.push(if o.kind == KIND_TOLD {
                note
            } else if note.chars().count() > TOAST_CHARS || note.contains('\n') {
                t!(
                    "넣지 않은 내 바꾸기가 있습니다(카드 {n}). 쓴 글은 카드 화면에 모두 남아 있습니다.",
                    n = n
                )
            } else {
                t!("넣지 않은 내 바꾸기(카드 {n}): {what}", n = n, what = note)
            });
        }
    }
    if seen.is_none_or(|v| top > v) {
        let _ = st.set_setting(&k, &top.max(seen.unwrap_or(0)).to_string());
    }
    out
}

pub(crate) fn view(sessions: &Sessions) -> SyncView {
    let c = ctx_any(sessions);
    let available = c
        .as_ref()
        .is_some_and(|c| dendra_core::hosting::hosted(&c.repo).is_some());
    let on = c
        .as_ref()
        .is_some_and(|c| is_on(sessions, c) && c.place.join(".git").is_dir());
    let (pending, waiting_turn, notices) = match &c {
        Some(c) => {
            let ops = sessions
                .store()
                .board_ops(&c.repo_key, &["pending", "turn_wait"])
                .unwrap_or_default();
            let d = sessions
                .store()
                .dropped_board_ops(&c.repo_key, 20)
                .unwrap_or_default();
            (
                ops.iter().filter(|o| o.state == "pending").count(),
                ops.iter().filter(|o| o.state == "turn_wait").count(),
                d,
            )
        }
        None => (0, 0, Vec::new()),
    };
    let (told, dropped): (Vec<_>, Vec<_>) = notices.into_iter().partition(|o| o.kind == KIND_TOLD);
    let shown = |list: Vec<dendra_core::store::BoardOp>| -> Vec<Dropped> {
        list.into_iter()
            .map(|o| Dropped {
                id: o.id,
                card: o.card,
                message: o.note.unwrap_or_default(),
                node: o.node,
                at: o.done_at.unwrap_or(o.created_at),
            })
            .collect()
    };
    let (told, dropped) = (shown(told), shown(dropped));
    let every = every(sessions);
    let interval = interval_for(sessions, on, pending);
    with_state(|s| {
        let banner = if !on {
            available.then(|| match &s.synced_at {
                Some(at) => t!(
                    "자동 맞추기 꺼짐(마지막으로 맞춘 시각 {at})",
                    at = dendra_core::clock::local_short(at)
                ),
                None => t!("자동 맞추기 꺼짐").to_string(),
            })
        } else if let Some(stop) = &s.stopped {
            Some(stop.clone())
        } else if s.auth_needed {
            Some(
                t!("git 로그인이 필요합니다. 준비 점검에서 회사 저장소 로그인을 확인하십시오.")
                    .to_string(),
            )
        } else if let Some(since) = &s.failing_since {
            let mins = dendra_core::clock::parse_utc(&dendra_core::clock::utc_now())
                .zip(dendra_core::clock::parse_utc(since))
                .map(|(a, b)| ((a - b) / 60).max(0))
                .unwrap_or(0);
            let m = pending + waiting_turn;
            Some(match (mins < 1, m == 0) {
                (true, true) => t!("회사 작업판과 맞추지 못했습니다.").to_string(),
                (false, true) => t!("회사 작업판과 {n}분째 맞추지 못했습니다.", n = mins),
                (true, false) => t!(
                    "회사 작업판과 맞추지 못했습니다. 내 바꾸기 {m}개는 이 PC에 있고 연결되면 올립니다.",
                    m = m
                ),
                (false, false) => t!(
                    "회사 작업판과 {n}분째 맞추지 못했습니다. 내 바꾸기 {m}개는 이 PC에 있고 연결되면 올립니다.",
                    n = mins,
                    m = m
                ),
            })
        } else {
            s.push_stopped.clone()
        };
        SyncView {
            available,
            on,
            every_secs: every,
            interval_secs: interval,
            window_open: windows_open(),
            pc: c.as_ref().map(|c| c.pc.clone()).unwrap_or_default(),
            synced_at: s.synced_at.clone(),
            failing_since: s.failing_since.clone(),
            error: s.error.clone(),
            auth_needed: s.auth_needed,
            limited: s.limited,
            push_stopped: s.push_stopped.clone(),
            stopped: s.stopped.clone(),
            pending,
            waiting_turn,
            banner,
            dropped,
            told,
            notices: s.notices.clone(),
            presence: s.presence.values().cloned().collect(),
            counters: s.counters.clone(),
            alerts: Vec::new(),
        }
    })
}

pub(crate) fn enable(sessions: &Sessions, done: &mut Vec<String>) -> Result<(), String> {
    let c = ctx_any(sessions).ok_or_else(dendra_core::hosting::words::no_repo)?;
    if dendra_core::hosting::hosted(&c.repo).is_none() {
        return Err(t!(
            "회사 저장소(GitHub·GitLab)에 이어진 지식 저장소에서만 작업판 자동 맞추기를 켤 수 있습니다. 먼저 `dndr hosting create` 또는 `dndr hosting link`로 이으십시오."
        )
        .to_string());
    }
    let _r = ROUND.lock().unwrap_or_else(|e| e.into_inner());
    with_state(|s| {
        s.stopped = None;
        s.private_ok = None;
        s.private_fail = None;
    });
    let origin = knowledge_origin(&c)?;
    let url = crate::hosting::check_private(sessions, &c.repo).map_err(|e| {
        t!(
            "회사 저장소가 비공개인지 확인하지 못해 켜지 않았습니다: {e}",
            e = clean(&e)
        )
    })?;
    if !crate::hosting::same_remote(&url, &origin) {
        return Err(t!(
            "지식 저장소의 회사 저장소 주소({origin})가 호스팅이 알린 주소({url})와 달라 켜지 않았습니다.",
            origin = clean(&origin),
            url = clean(&url)
        ));
    }
    set_aside_other_company(sessions, &c, &url)?;
    init_place(&c)?;
    push_goes_to(&c, &origin)?;
    crate::cards::retry_unrecorded(sessions);
    let had = rev(&c.place, "HEAD").is_some();
    keep_nodes(sessions, &c);
    let deadline = Some(Instant::now() + NET_TIMEOUT);
    let remote = ls_remote(&c, deadline).map_err(|e| e.text())?;
    let lang = dendra_core::lang::repo(&c.repo);
    let mut imports = false;
    match &remote.board {
        Some(_) => {
            fetch(&c, &[board_refspec()], deadline).map_err(|e| e.text())?;
            let tip = received_tip(&c)?;
            vet(&c, &tip)?;
            {
                let _g = board_lock();
                manual_check(sessions, &c, &tip)?;
                g(&c.place, &["reset", "--quiet", "--hard", &tip])?;
            }
            imports = true;
        }
        None => {
            let _g = board_lock();
            let names = known_cards(&c.repo);
            std::fs::create_dir_all(c.place.join(dendra_core::paths::native(board::CARDS_DIR)))
                .map_err(|e| e.to_string())?;
            std::fs::write(c.place.join(bs::README), bs::readme_text())
                .map_err(|e| e.to_string())?;
            for (name, text) in &names {
                std::fs::write(
                    c.place
                        .join(dendra_core::paths::native(board::CARDS_DIR))
                        .join(name),
                    text,
                )
                .map_err(|e| e.to_string())?;
            }
            g(&c.place, &["add", "-A"])?;
            g(
                &c.place,
                &[
                    "commit",
                    "--quiet",
                    "--allow-empty",
                    "-m",
                    t_in!(lang, "작업판 시작(지식 저장소의 카드를 옮겨 옴)"),
                ],
            )?;
            let head = rev(&c.place, "HEAD").unwrap_or_default();
            with_state(|s| s.counters.push += 1);
            match g_net(
                &c.place,
                &[
                    "push",
                    "--quiet",
                    "origin",
                    &format!("{head}:refs/heads/{}", bs::BRANCH),
                ],
                deadline,
            ) {
                Ok(_) => {
                    let _ = g(&c.place, &["update-ref", REMOTE_BOARD, &head]);
                    set_base(sessions, &c, &head);
                    done.push(t!(
                        "회사 저장소에 작업판 갈래를 만들고 카드 {n}개를 옮겨 담았습니다.",
                        n = names.len()
                    ));
                }
                Err(_) => {
                    fetch(&c, &[board_refspec()], deadline).map_err(|e| e.text())?;
                    let tip = received_tip(&c)?;
                    vet(&c, &tip)?;
                    if had {
                        manual_check(sessions, &c, &tip)?;
                    }
                    g(&c.place, &["reset", "--quiet", "--hard", &tip])?;
                    imports = true;
                }
            }
        }
    }
    if imports {
        let tip = rev(&c.place, REMOTE_BOARD).unwrap_or_default();
        if sessions
            .store()
            .setting(&key(KEY_BASE, &c.repo_key))
            .ok()
            .flatten()
            .is_none_or(|b| b.is_empty())
        {
            set_base(sessions, &c, &tip);
        }
        let b = replay_board(&c);
        let mut n = 0;
        for (name, text) in known_cards(&c.repo) {
            let Some(number) = board::number_of(&name) else {
                continue;
            };
            let file = format!("{}/{name}", board::CARDS_DIR);
            if std::fs::read_to_string(c.place.join(dendra_core::paths::native(&file)))
                .is_ok_and(|have| same_text(&have, &text))
            {
                continue;
            }
            let card = b.parse_card(number, &format!("{}/{name}", board::CARDS_DIR), &text);
            let op = Op::Import {
                title: card.title.clone(),
                text,
            };
            let body = serde_json::to_string(&op).map_err(|e| e.to_string())?;
            let st = sessions.store();
            let today = st.today()?;
            st.add_board_op(&NewBoardOp {
                repo: &c.repo_key,
                card: number,
                kind: op.kind(),
                body: &body,
                who: &os_user(),
                node: None,
                today: &today,
                state: "pending",
            })?;
            n += 1;
        }
        done.push(if n > 0 {
            t!(
                "회사 작업판을 받았습니다. 이 PC에만 있던 카드 {n}개를 올립니다.",
                n = n
            )
        } else {
            t!("회사 작업판을 받았습니다.").to_string()
        });
    }
    sessions
        .store()
        .set_setting(&key(KEY_ON, &c.repo_key), "1")?;
    if let Some(n) = retire_cards(&c, lang) {
        done.push(n);
    }
    drop(_r);
    with_state(|s| s.presence_dirty = true);
    kick();
    Ok(())
}

fn known_cards(repo: &Path) -> Vec<(String, String)> {
    let o = opts(git::TIMEOUT).read_only();
    let list = git::text(
        repo,
        &[
            "ls-tree",
            "--name-only",
            "HEAD",
            &format!("{}/", board::CARDS_DIR),
        ],
        &o,
    )
    .unwrap_or_default();
    let mut out = Vec::new();
    for path in list.lines() {
        let name = path.rsplit('/').next().unwrap_or_default().to_string();
        if board::number_of(&name).is_none() {
            continue;
        }
        if let Ok(text) = git::text(repo, &["show", &format!("HEAD:{path}")], &o) {
            out.push((name, text));
        }
    }
    out
}

fn retire_cards(c: &Ctx, lang: dendra_core::lang::Lang) -> Option<String> {
    let names = known_cards(&c.repo);
    if names.is_empty() {
        return None;
    }
    let dirty = git::text(
        &c.repo,
        &[
            "status",
            "--porcelain",
            "--",
            &format!("{}/", board::CARDS_DIR),
        ],
        &opts(git::TIMEOUT).read_only(),
    );
    match dirty {
        Ok(d) if d.trim().is_empty() => {}
        Ok(d) => {
            let files: Vec<String> = d
                .lines()
                .map(|l| l.get(3..).unwrap_or(l).trim().to_string())
                .take(10)
                .collect();
            return Some(t!(
                "지식 저장소의 옛 카드 폴더에 커밋하지 않은 고침이 있어 정리하지 않았습니다(옮겨 간 것은 커밋된 판입니다): {files}. 고침을 커밋하거나 되돌린 뒤 `dndr board sync on`을 다시 하면 옮기고 정리합니다.",
                files = files.join(", ")
            ));
        }
        Err(e) => {
            return Some(t!(
                "지식 저장소의 옛 카드 폴더를 정리하지 못했습니다: {e}",
                e = clean(&e)
            ));
        }
    }
    let dir = c.repo.join(dendra_core::paths::native(board::CARDS_DIR));
    let mut paths = Vec::new();
    for (name, _) in &names {
        let _ = std::fs::remove_file(dir.join(name));
        paths.push(format!("{}/{name}", board::CARDS_DIR));
    }
    let readme = format!("{}/README.md", board::CARDS_DIR);
    let _ = std::fs::create_dir_all(&dir);
    let text = t_in!(
        lang,
        "# 카드\n\n카드는 회사 저장소의 작업판 갈래(`dendra/board`)에 있습니다. Dendra가 자동으로 맞춥니다.\n"
    );
    std::fs::write(dir.join("README.md"), text).ok()?;
    paths.push(readme);
    match board::git::commit_paths(&c.repo, &paths, t_in!(lang, "카드를 작업판 갈래로 옮김"))
    {
        Ok(h) => Some(t!(
            "지식 저장소의 옛 카드 폴더를 안내 파일로 바꾸는 커밋을 준비했습니다({hash}). 올리기를 누르면 승인을 거쳐 회사에 갑니다.",
            hash = h
        )),
        Err(e) => Some(t!(
            "지식 저장소의 옛 카드 폴더를 정리하지 못했습니다: {e}",
            e = e
        )),
    }
}

pub(crate) fn auto_on(sessions: &Sessions, done: &mut Vec<String>, notices: &mut Vec<String>) {
    let Some(c) = ctx_any(sessions) else {
        return;
    };
    if sessions
        .store()
        .setting(&key(KEY_ON, &c.repo_key))
        .ok()
        .flatten()
        .is_some()
    {
        return;
    }
    let has = git::run(
        &c.repo,
        &[
            "ls-remote",
            "--heads",
            "origin",
            &format!("refs/heads/{}", bs::BRANCH),
        ],
        &Opts::new(NET_TIMEOUT).env(net_env()),
    )
    .ok()
    .filter(|o| o.success)
    .is_some_and(|o| !o.stdout_text().trim().is_empty());
    if !has {
        return;
    }
    let mut d = Vec::new();
    match enable(sessions, &mut d) {
        Ok(()) => {
            done.push(
                t!("회사 작업판 자동 맞추기를 켰습니다(끄기: `dndr board sync off`).").to_string(),
            );
            done.extend(d);
        }
        Err(e) => notices.push(t!("회사 작업판 자동 맞추기를 켜지 못했습니다: {e}", e = e)),
    }
}

// ------------------------------------------------------------------------------------------------

fn interval_for(sessions: &Sessions, on: bool, pending: usize) -> u64 {
    if !on {
        return bs::EVERY_CLOSED;
    }
    let every = every(sessions);
    with_state(|s| {
        if s.auth_needed || s.limited {
            bs::EVERY_CLOSED
        } else if s.fails > 0 {
            BACKOFF[(s.fails as usize - 1).min(BACKOFF.len() - 1)]
        } else if pending > 0 || windows_open() {
            every
        } else {
            bs::EVERY_CLOSED
        }
    })
}

fn card_pcs(c: &Ctx) -> HashSet<String> {
    let mut out = HashSet::new();
    let Ok(rd) = std::fs::read_dir(c.place.join(dendra_core::paths::native(board::CARDS_DIR)))
    else {
        return out;
    };
    for e in rd.flatten() {
        let Ok(text) = std::fs::read_to_string(e.path()) else {
            continue;
        };
        for (i, _) in text.match_indices('@') {
            if let Some(tag) = text.get(i + 1..i + 9)
                && board::is_pc_tag(tag)
            {
                out.insert(tag.to_string());
            }
        }
    }
    out
}

fn presence_times(c: &Ctx) -> HashMap<String, i64> {
    let head = format!("refs/remotes/origin/{}", bs::PRESENCE_PREFIX);
    let out = g(
        &c.place,
        &[
            "for-each-ref",
            "--format=%(committerdate:unix) %(refname)",
            &head,
        ],
    )
    .unwrap_or_default();
    out.lines()
        .filter_map(|l| {
            let (t, name) = l.split_once(' ')?;
            let pc = name.trim().strip_prefix(&head)?;
            Some((pc.to_string(), t.trim().parse().ok()?))
        })
        .collect()
}

fn jitter() -> i64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(0);
    (h.finish() % 5) as i64 - 2
}

pub(crate) fn start(sessions: Arc<Sessions>) {
    let _ = sessions.store().release_all_turn_ops();
    with_state(|s| s.presence_dirty = true);
    let _ = std::thread::Builder::new()
        .name("board-sync".into())
        .spawn(move || {
            let mut first = true;
            let mut pruned: Option<Instant> = None;
            loop {
                if pruned.is_none_or(|t| t.elapsed() >= PRUNE_EVERY) {
                    pruned = Some(Instant::now());
                    if let Ok(n) = prune_old(&sessions.store(), PRUNE_DAYS)
                        && n > 0
                    {
                        eprintln!(
                            "dndr daemon: {}",
                            t!("작업판의 오래된 바꾸기 줄 {n}개를 지웠다.", n = n)
                        );
                    }
                }
                let c = ctx(&sessions);
                if let Some(c) = &c {
                    if first {
                        let _ = may_push(&sessions, c);
                        first = false;
                    }
                    if let Err(e) = round(&sessions, None) {
                        eprintln!(
                            "dndr daemon: {}",
                            t!("작업판 맞추기 실패(뒤에서 다시 한다): {e}", e = clean(&e))
                        );
                    }
                    run_after_done(&sessions);
                }
                let pending = c
                    .as_ref()
                    .and_then(|c| sessions.store().board_ops(&c.repo_key, &["pending"]).ok())
                    .map_or(0, |o| o.len());
                let secs = interval_for(&sessions, c.is_some(), pending);
                with_state(|s| s.interval = secs);
                let wait = Duration::from_secs(
                    secs.saturating_add_signed(jitter())
                        .clamp(1, bs::MAX_EVERY + 2),
                );
                let (m, cv) = &KICK;
                let mut k = m.lock().unwrap_or_else(|e| e.into_inner());
                let until = Instant::now() + wait;
                while !*k {
                    let now = Instant::now();
                    if now >= until {
                        break;
                    }
                    k = cv
                        .wait_timeout(k, until - now)
                        .unwrap_or_else(|e| e.into_inner())
                        .0;
                }
                *k = false;
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use dendra_core::paths;

    fn git(dir: &Path, args: &[&str]) {
        let o = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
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

    fn git_out(dir: &Path, args: &[&str]) -> String {
        let o = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(o.status.success(), "git {args:?}");
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    }

    fn init(dir: &Path) {
        git(dir, &["init", "-q"]);
        git(dir, &["config", "user.name", "시험 사용자"]);
        git(dir, &["config", "user.email", "test@example.invalid"]);
        git(dir, &["config", "core.autocrlf", "false"]);
    }

    #[test]
    fn pc_표시는_동시에_불러도_하나만_만들어진다() {
        for round in 0..5 {
            let tmp = crate::scratch::Scratch::new(&format!("PC 표시 동시 {round}"));
            let data = tmp.join(paths::native(r"데이터 폴더\Dendra 자료"));
            std::fs::create_dir_all(&data).unwrap();
            let gate = std::sync::Arc::new(std::sync::Barrier::new(8));
            let hands: Vec<_> = (0..8)
                .map(|_| {
                    let (data, gate) = (data.clone(), gate.clone());
                    std::thread::spawn(move || {
                        gate.wait();
                        pc_tag(&data).unwrap()
                    })
                })
                .collect();
            let tags: Vec<String> = hands.into_iter().map(|h| h.join().unwrap()).collect();
            assert!(tags.iter().all(|t| t == &tags[0]), "{tags:?}");
            assert!(board::is_pc_tag(&tags[0]));
            let saved = std::fs::read_to_string(data.join("board-sync").join("pc")).unwrap();
            assert_eq!(saved.trim(), tags[0]);
        }
    }

    #[test]
    fn 턴_안의_바꾸기는_턴이_끝난_뒤에_올린다() {
        let tmp = crate::scratch::Scratch::new("작업판 턴 끝 기다림");
        let root = tmp.to_path_buf();
        let repo = root.join(paths::native(r"회사 자료\지식 저장소"));
        copy_dir(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("..")
                .join("template")
                .join("ko"),
            &repo,
        );
        init(&repo);
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", "뼈대"]);
        let place = root.join(paths::native(r"데이터 폴더\board-sync\자리"));
        std::fs::create_dir_all(&place).unwrap();
        init(&place);
        let db = root.join(paths::native(r"데이터 폴더\dendra.db"));
        let key = repo.to_string_lossy().into_owned();
        let st = Store::open(&db).unwrap();
        let b = Board::synced(&repo, &place, "a1b2c3d4")
            .with_recorder(recorder(db.clone(), key.clone()));
        let new = NewCard {
            title: "턴 시험".into(),
            service: None,
            feature: None,
            role: None,
            conditions: vec!["하나".into()],
            body: None,
            requester: "김 대표".into(),
        };
        b.create(&new, "2026-12-20").unwrap();
        {
            let _turn = TurnScope::enter(Some(7));
            b.note(1, "턴 안 기록", "기록", "2026-12-20").unwrap();
        }
        b.note(1, "사람 기록", "기록", "2026-12-20").unwrap();
        let ops = st.board_ops(&key, &["pending", "turn_wait"]).unwrap();
        let kinds: Vec<(&str, &str, Option<i64>)> = ops
            .iter()
            .map(|o| (o.kind.as_str(), o.state.as_str(), o.node))
            .collect();
        assert_eq!(
            kinds,
            [
                ("create", "pending", None),
                ("note", "turn_wait", Some(7)),
                ("note", "pending", None)
            ]
        );
        assert!(ops.iter().all(|o| o.commit_hash.is_some()));
        let (push, held, already) = split_ops(&ops, &HashSet::new());
        assert_eq!(push.iter().map(|o| o.id).collect::<Vec<_>>(), [ops[0].id]);
        assert_eq!(
            held.iter().map(|o| o.id).collect::<Vec<_>>(),
            [ops[1].id, ops[2].id]
        );
        assert!(already.is_empty());
        let remote: HashSet<String> = [ops[0].commit_hash.clone().unwrap()].into();
        let (push, _, already) = split_ops(&ops, &remote);
        assert!(push.is_empty());
        assert_eq!(already, [ops[0].id]);
        assert_eq!(st.release_turn_ops(7).unwrap(), 1);
        let ops = st.board_ops(&key, &["pending", "turn_wait"]).unwrap();
        assert!(ops.iter().all(|o| o.state == "pending"), "{ops:?}");
        let (push, held, _) = split_ops(&ops, &HashSet::new());
        assert_eq!(push.len(), 3);
        assert!(held.is_empty());
    }

    #[test]
    fn 네트워크_실패를_가린다() {
        assert!(matches!(
            classify("remote: HTTP 429 Too Many Requests"),
            Net::Limit(_)
        ));
        assert!(matches!(
            classify(
                "fatal: unable to access 'https://github.com/a/b.git/': The requested URL returned error: 429"
            ),
            Net::Limit(_)
        ));
        assert!(matches!(
            classify(
                r"fatal: 'C:\회사 4290\board-sync\a429b\없는 원격.git' does not appear to be a git repository"
            ),
            Net::Other(_)
        ));
        assert!(matches!(
            classify(
                "fatal: could not read Username for 'https://github.com': terminal prompts disabled"
            ),
            Net::Auth(_)
        ));
        assert!(matches!(
            classify("fatal: Authentication failed for 'https://gitlab.com/a/b.git/'"),
            Net::Auth(_)
        ));
        assert!(matches!(
            classify(
                "fatal: unable to access 'https://github.com/a/b.git/': Could not resolve host"
            ),
            Net::Other(_)
        ));
        assert_eq!(repo_mark(r"C:\회사\지식"), repo_mark(r"c:\회사\지식"));
        assert_eq!(repo_mark("x").len(), 12);
    }

    #[test]
    fn 묻지_않고_로그인_정보를_싣지_않는다() {
        let env: HashMap<String, std::ffi::OsString> = net_env().into_iter().collect();
        assert_eq!(env["GCM_INTERACTIVE"], "false");
        assert_eq!(env["GIT_TERMINAL_PROMPT"], "0");
        assert_eq!(env["GIT_ASKPASS"], "");
        assert_eq!(env["SSH_ASKPASS_REQUIRE"], "never");
        let o = opts(git::TIMEOUT);
        assert_eq!(o.env.len(), env.len());
        let n = classify(
            "fatal: unable to access 'https://kim:ghp_secret@github.com/a/b.git/': Could not resolve host",
        );
        assert!(!n.text().contains("ghp_secret"), "{n:?}");
        assert!(n.text().contains("github.com/a/b.git"), "{n:?}");
        assert!(secret_refused("https://kim:ghp_secret@github.com/a/b.git").contains("github.com"));
        assert!(
            !secret_refused("https://kim:ghp_secret@github.com/a/b.git").contains("ghp_secret")
        );
        assert!(same_text(
            "# 001 가\r\n\n- 상태: 대기\r\n",
            "# 001 가\n\n- 상태: 대기\n\n"
        ));
        assert!(!same_text(
            "# 001 가\n- 상태: 대기\n",
            "# 001 가\n- 상태: 완료\n"
        ));
    }

    #[test]
    fn 비공개_확인은_실패도_기억한다() {
        let now = Instant::now();
        let origin = "https://github.com/acme/board.git";
        let mut s = State {
            private_fail: Some((now, origin.into(), "공개 저장소".into())),
            ..State::default()
        };
        assert_eq!(
            remembered(&s, origin, now + Duration::from_secs(30)),
            Some(Err("공개 저장소".into()))
        );
        assert_eq!(
            remembered(&s, origin, now + Duration::from_secs(9 * 60)),
            Some(Err("공개 저장소".into()))
        );
        assert_eq!(remembered(&s, origin, now + PRIVATE_FAIL_FRESH), None);
        assert_eq!(
            remembered(&s, "https://github.com/acme/other.git", now),
            None
        );
        s.private_fail = None;
        s.private_ok = Some((now, origin.into()));
        assert_eq!(remembered(&s, origin, now), Some(Ok(())));
        assert_eq!(remembered(&s, origin, now + PRIVATE_FRESH), None);
        assert_eq!(remembered(&State::default(), origin, now), None);
    }

    #[test]
    fn 번호_상한의_카드와_겹쳐도_이어진_번호로_옮겨_온다() {
        let tmp = crate::scratch::Scratch::new("작업판 번호 상한");
        let root = tmp.to_path_buf();
        let repo = root.join(paths::native(r"회사 자료\지식 저장소"));
        copy_dir(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("..")
                .join("template")
                .join("ko"),
            &repo,
        );
        init(&repo);
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", "뼈대"]);
        let data = root.join(paths::native(r"데이터 폴더\Dendra"));
        std::fs::create_dir_all(&data).unwrap();
        let key = repo.to_string_lossy().into_owned();
        let s = Sessions::new(
            Store::open(&dendra_core::paths::db_path(&data)).unwrap(),
            Box::new(dendra_core::adapter::claude::ClaudeAdapter),
            crate::transcript::Backup::new(data.join("transcripts")),
        )
        .with_data(data.clone());
        s.store().set_setting(SETTING_KNOWLEDGE_REPO, &key).unwrap();
        let c = ctx_any(&s).unwrap();
        let place = c.place.clone();
        std::fs::create_dir_all(&place).unwrap();
        init(&place);
        let remote = Board::synced(&repo, &place, &c.pc);
        let new = |title: &str| NewCard {
            title: title.into(),
            service: None,
            feature: None,
            role: None,
            conditions: vec!["하나".into()],
            body: None,
            requester: "김 대표".into(),
        };
        remote
            .create_at(&new("회사 카드"), "2026-12-20", Some(board::MAX_NUMBER))
            .unwrap();
        let mine = |n: u32, title: &str| {
            let text = format!(
                "# {n:03} {title}\n\n- 상태: 대기\n\n## 완료 조건\n- [ ] 하나\n\n## 기록\n"
            );
            let body = serde_json::to_string(&Op::Import {
                title: title.into(),
                text,
            })
            .unwrap();
            s.store()
                .add_board_op(&NewBoardOp {
                    repo: &key,
                    card: n,
                    kind: "import",
                    body: &body,
                    who: "시험",
                    node: None,
                    today: "2026-12-20",
                    state: "pending",
                })
                .unwrap()
        };
        let full = mine(board::MAX_NUMBER, "겹친 카드");
        let fine = mine(7, "빈 번호 카드");
        let ops = s.store().board_ops(&key, &["pending"]).unwrap();
        let done = replay(&s, &c, &ops, true).unwrap();
        assert_eq!(done, [full, fine]);
        assert!(s.store().dropped_board_ops(&key, 20).unwrap().is_empty());
        let b = Board::synced(&repo, &place, &c.pc);
        assert!(b.get(7).is_ok());
        assert_eq!(b.get(8).unwrap().title, "겹친 카드");
        assert_eq!(b.get(board::MAX_NUMBER).unwrap().title, "회사 카드");
        assert_eq!(
            b.create(&new("새 카드"), "2026-12-20").unwrap().cards[0].number,
            9
        );
    }

    fn setup(name: &str) -> (crate::scratch::Scratch, Sessions, Ctx, PathBuf, String) {
        let tmp = crate::scratch::Scratch::new(name);
        let root = tmp.to_path_buf();
        let repo = root.join(paths::native(r"회사 자료\지식 저장소"));
        copy_dir(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("..")
                .join("template")
                .join("ko"),
            &repo,
        );
        init(&repo);
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", "뼈대"]);
        let data = root.join(paths::native(r"데이터 폴더\Dendra"));
        std::fs::create_dir_all(&data).unwrap();
        let key = repo.to_string_lossy().into_owned();
        let s = Sessions::new(
            Store::open(&dendra_core::paths::db_path(&data)).unwrap(),
            Box::new(dendra_core::adapter::claude::ClaudeAdapter),
            crate::transcript::Backup::new(data.join("transcripts")),
        )
        .with_data(data.clone());
        s.store().set_setting(SETTING_KNOWLEDGE_REPO, &key).unwrap();
        let c = ctx_any(&s).unwrap();
        std::fs::create_dir_all(&c.place).unwrap();
        init(&c.place);
        (tmp, s, c, repo, key)
    }

    fn new_card(title: &str) -> NewCard {
        NewCard {
            title: title.into(),
            service: None,
            feature: None,
            role: None,
            conditions: vec!["하나".into()],
            body: None,
            requester: "김 대표".into(),
        }
    }

    fn rev_parse(dir: &Path) -> String {
        let o = std::process::Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(dir)
            .output()
            .unwrap();
        String::from_utf8(o.stdout).unwrap().trim().to_string()
    }

    #[test]
    fn 일부만_넣은_고침은_한_번만_알린다() {
        let (_tmp, s, c, repo, rk) = setup("작업판 일부 넣기");
        let b = Board::synced(&repo, &c.place, &c.pc);
        b.create(&new_card("처음"), "2026-12-23").unwrap();
        b.edit(1, None, Some(&["남".to_string()]), "남", "2026-12-23")
            .unwrap();
        let op = Op::Edit {
            title_from: "처음".into(),
            title_to: Some("내 제목".into()),
            conditions_from: vec!["하나".into()],
            conditions_to: Some(vec!["내".into(), "둘".into()]),
            by: "나".into(),
        };
        s.store()
            .add_board_op(&NewBoardOp {
                repo: &rk,
                card: 1,
                kind: "edit",
                body: &serde_json::to_string(&op).unwrap(),
                who: "나",
                node: None,
                today: "2026-12-23",
                state: "pending",
            })
            .unwrap();
        let ops = s.store().board_ops(&rk, &["pending"]).unwrap();
        let before = rev_parse(&c.place);
        assert_eq!(replay(&s, &c, &ops, true).unwrap().len(), 1);
        let card = b.get(1).unwrap();
        assert_eq!(card.title, "내 제목");
        let texts: Vec<_> = card.conditions.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, ["남", "둘"]);
        let dropped = s.store().board_ops(&rk, &["dropped"]).unwrap();
        assert_eq!(dropped.len(), 1);
        let note = dropped[0].note.clone().unwrap();
        assert!(note.contains("'내'") && !note.contains("내 제목"), "{note}");
        git(&c.place, &["reset", "-q", "--hard", &before]);
        let ops = s.store().board_ops(&rk, &["pending"]).unwrap();
        assert_eq!(replay(&s, &c, &ops, true).unwrap().len(), 1);
        assert_eq!(b.get(1).unwrap().title, "내 제목");
        assert_eq!(s.store().board_ops(&rk, &["dropped"]).unwrap().len(), 1);
    }

    #[test]
    fn unknown_hand_edits_stop_the_sync() {
        let (_tmp, s, c, _repo, _rk) = setup("손으로 고친 것 확인");
        manual_check(&s, &c, "HEAD").unwrap();
        std::fs::write(c.place.join("하나.md"), "하나").unwrap();
        g(&c.place, &["add", "-A"]).unwrap();
        g(&c.place, &["commit", "-q", "-m", "하나"]).unwrap();
        let tip = rev_parse(&c.place);
        let kept = || g(&c.place, &["branch", "--list", "dendra/kept/*"]).unwrap();
        manual_check(&s, &c, &tip).unwrap();
        assert_eq!(kept(), "");
        std::fs::write(c.place.join("손으로.md"), "고침").unwrap();
        let at = g(&c.place, &["rev-parse", "--git-path", "index"]).unwrap();
        let index = c.place.join(at.trim());
        let good = std::fs::read(&index).unwrap();
        std::fs::write(&index, "깨진 것").unwrap();
        assert!(manual_check(&s, &c, &tip).is_err());
        std::fs::write(&index, good).unwrap();
        manual_check(&s, &c, &tip).unwrap();
        assert!(kept().contains("dendra/kept/board-"));
    }

    fn pend(s: &Sessions, rk: &str, card: u32, op: &Op) -> i64 {
        s.store()
            .add_board_op(&NewBoardOp {
                repo: rk,
                card,
                kind: op.kind(),
                body: &serde_json::to_string(op).unwrap(),
                who: "나",
                node: None,
                today: "2026-12-30",
                state: "pending",
            })
            .unwrap()
    }

    fn create_op(title: &str, number: u32) -> Op {
        Op::Create {
            new: new_card(title),
            number,
        }
    }

    #[test]
    fn 번호가_바뀌면_뒤에_적은_바꾸기도_따라간다() {
        let (_tmp, s, c, repo, rk) = setup("뒤따르는 번호");
        let b = Board::synced(&repo, &c.place, &c.pc);
        b.create(&new_card("남의 카드"), "2026-12-30").unwrap();
        let made = pend(&s, &rk, 1, &create_op("내 카드", 1));
        let ops = s.store().board_ops(&rk, &["pending"]).unwrap();
        let note = pend(&s, &rk, 1, &create_op("뒤에 적은 것", 1));
        assert_eq!(replay(&s, &c, &ops, true).unwrap(), [made]);
        assert_eq!(b.get(2).unwrap().title, "내 카드");
        assert_eq!(s.store().board_op(note).unwrap().unwrap().card, 2);
    }

    #[test]
    fn 커밋하지_못하면_얹은_것으로_세지_않는다() {
        let (_tmp, s, c, repo, rk) = setup("커밋 실패");
        let b = Board::synced(&repo, &c.place, &c.pc);
        b.create(&new_card("처음"), "2026-12-30").unwrap();
        let hooks = c.place.join(".git").join("hooks");
        std::fs::create_dir_all(&hooks).unwrap();
        let hook = hooks.join("pre-commit");
        std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let id = pend(&s, &rk, 2, &create_op("둘째", 2));
        let ops = s.store().board_ops(&rk, &["pending"]).unwrap();
        assert!(replay(&s, &c, &ops, true).is_err());
        assert_eq!(s.store().board_op(id).unwrap().unwrap().state, "pending");
        assert!(!edited(&c).unwrap());
        std::fs::remove_file(&hook).unwrap();
        assert_eq!(replay(&s, &c, &ops, true).unwrap(), [id]);
        assert_eq!(b.get(2).unwrap().title, "둘째");
    }

    #[test]
    fn 올리지_못한_카드도_바뀐_번호로_돌려준다() {
        let (_tmp, s, c, repo, rk) = setup("못 올린 번호");
        let b = Board::synced(&repo, &c.place, &c.pc);
        let other = b.create(&new_card("남의 카드"), "2026-12-30").unwrap();
        b.create(&new_card("내 카드"), "2026-12-30").unwrap();
        let id = pend(&s, &rk, 2, &create_op("내 카드", 2));
        s.store().set_setting(&key(KEY_ON, &rk), "0").unwrap();
        let mut ch = Change {
            cards: other.cards.clone(),
            ..Change::none()
        };
        assert!(!settle_create(&s, &mut ch, &[id]));
        assert_eq!(ch.cards[0].number, 2);
        assert_eq!(ch.cards[0].title, "내 카드");
    }

    #[test]
    fn 다른_회사_저장소를_이으면_앞_작업판을_쓰지_않는다() {
        let (_tmp, s, c, repo, rk) = setup("회사 바뀜");
        git(
            &repo,
            &[
                "remote",
                "add",
                "origin",
                "https://example.invalid/a/one.git",
            ],
        );
        init_place(&c).unwrap();
        let b = Board::synced(&repo, &c.place, &c.pc);
        b.create(&new_card("앞 회사 카드"), "2026-12-30").unwrap();
        s.store().set_setting(&key(KEY_BASE, &rk), "abc").unwrap();
        let id = pend(&s, &rk, 1, &create_op("앞 회사 카드", 1));
        let renamed = "https://example.invalid/a/renamed.git";
        set_aside_other_company(&s, &c, renamed).unwrap();
        assert!(b.get(1).is_ok());
        std::fs::rename(repo.join(".git"), repo.join("옛 git")).unwrap();
        init(&repo);
        git(&repo, &["commit", "-q", "--allow-empty", "-m", "다른 회사"]);
        let two = "https://example.invalid/b/two.git";
        git(&repo, &["remote", "add", "origin", two]);
        set_aside_other_company(&s, &c, two).unwrap();
        assert!(!c.place.exists());
        let old = std::fs::read_dir(c.place.parent().unwrap())
            .unwrap()
            .flatten()
            .find(|e| e.file_name().to_string_lossy().contains("-old-"))
            .unwrap();
        assert!(old.path().join(".git").is_dir());
        assert_eq!(s.store().board_op(id).unwrap().unwrap().state, "dropped");
        assert_eq!(
            s.store().setting(&key(KEY_BASE, &rk)).unwrap().as_deref(),
            Some("")
        );
        init_place(&c).unwrap();
        assert!(rev(&c.place, "HEAD").is_none());
    }

    #[test]
    fn 올리는_곳이_다르면_올리지_않는다() {
        let (_tmp, s, c, _repo, _rk) = setup("올리는 주소");
        let origin = "https://example.invalid/a/one.git";
        git(&c.place, &["remote", "add", "origin", origin]);
        push_goes_to(&c, origin).unwrap();
        let from = "https://example.invalid/";
        git(
            &c.place,
            &["config", "url.git@example.invalid:.pushInsteadOf", from],
        );
        push_goes_to(&c, origin).unwrap();
        git(
            &c.place,
            &[
                "config",
                "--unset-all",
                "url.git@example.invalid:.pushInsteadOf",
            ],
        );
        git(
            &c.place,
            &["config", "url.https://other.invalid/.pushInsteadOf", from],
        );
        assert!(push_goes_to(&c, origin).is_err());
        assert!(private_ok(&s, &c).unwrap_err().contains("other.invalid"));
    }

    fn commit_as(dir: &Path, who: &str, files: &[(&str, &str)]) {
        for (path, text) in files {
            let p = dir.join(paths::native(path));
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, text).unwrap();
        }
        git(dir, &["add", "-A"]);
        git(
            dir,
            &[
                "-c",
                &format!("user.name={who}"),
                "commit",
                "-q",
                "-m",
                "다른 PC",
            ],
        );
    }

    #[test]
    fn 받은_댓글과_크게_건너뛴_번호를_표시한다() {
        let (_tmp, s, c, repo, _key) = setup("작업판 받은 댓글");
        let b = Board::synced(&repo, &c.place, &c.pc);
        b.create(&new_card("첫 카드"), "2026-12-20").unwrap();
        let base = rev_parse(&c.place);
        commit_as(
            &c.place,
            "김\u{202E} 담당",
            &[
                (
                    "board/comments/001/20261220T100000Z-aaaaaaaa.md",
                    "- 쓴 사람: 이 대표\n- 시각: 2026-12-20T10:00:00Z\n\n제가 확인했습니다\n",
                ),
                (
                    "board/cards/999999-튄-카드.md",
                    "# 999999 튄 카드\n\n- 상태: 대기\n\n## 완료 조건\n- [ ] 하나\n\n## 기록\n",
                ),
            ],
        );
        commit_as(
            &c.place,
            "김 담당",
            &[(
                "board/comments/001/20261220T110000Z-aaaaaaaa.md",
                "- 쓴 사람: 김 담당\n- 시각: 2026-12-20T11:00:00Z\n\n맞는 댓글\n",
            )],
        );
        let tip = rev_parse(&c.place);
        received(&s, &c, Some(&base), &tip);
        let flags = load_flags(&s, &c);
        let one = flags.get(&1).expect("카드 1의 표시");
        assert_eq!(one.len(), 1, "{one:?}");
        assert_eq!(one[0].author, "김 담당");
        assert!(
            one[0]
                .reasons
                .iter()
                .any(|r| r.contains("이 대표") && r.contains("김 담당")),
            "{one:?}"
        );
        let far = flags
            .get(&board::MAX_NUMBER)
            .expect("크게 건너뛴 카드의 표시");
        assert!(
            far[0]
                .reasons
                .iter()
                .any(|r| r.contains("999999") && r.contains("001")),
            "{far:?}"
        );
        assert_eq!(
            b.create(&new_card("다음 카드"), "2026-12-20")
                .unwrap()
                .cards[0]
                .number,
            2
        );
        s.store()
            .set_setting(&key(KEY_ON, &c.repo_key), "1")
            .unwrap();
        let mut card = b.get(1).unwrap();
        card.assignee = Some(format!("이\u{202E} 담당{}", "가".repeat(200)));
        card.requester = Some("김\u{2066} 대표\t".into());
        fill(&s, std::slice::from_mut(&mut card), true);
        let a = card.assignee.unwrap();
        assert!(
            a.starts_with("이 담당") && a.chars().count() == board::NAME_MAX,
            "{a}"
        );
        assert_eq!(card.requester.as_deref(), Some("김 대표"));
        let sync = card.sync.unwrap();
        assert!(sync.comments.iter().any(|c| c.comment.author == "이 대표"));
        assert!(
            sync.flags.iter().all(|f| f.author == "김 담당"),
            "{:?}",
            sync.flags
        );
    }

    #[test]
    fn 알림은_데몬_기준으로_한_번만_싣는다() {
        let (_tmp, s, _c, _repo, key) = setup("작업판 알림 기준");
        let drop = |why: &str| {
            let id = s
                .store()
                .add_board_op(&NewBoardOp {
                    repo: &key,
                    card: 3,
                    kind: "note",
                    body: "{}",
                    who: "시험",
                    node: None,
                    today: "2026-12-20",
                    state: "pending",
                })
                .unwrap();
            s.store()
                .set_board_op_state(id, "dropped", Some(why))
                .unwrap();
        };
        drop("지난 까닭");
        let first = alerts(&s);
        assert!(!first.iter().any(|a| a.contains("지난 까닭")), "{first:?}");
        drop("새 까닭 077");
        let a = alerts(&s);
        assert_eq!(
            a.iter().filter(|x| x.contains("새 까닭 077")).count(),
            1,
            "{a:?}"
        );
        assert!(a.iter().any(|x| x.contains("003")), "{a:?}");
        assert!(!alerts(&s).iter().any(|x| x.contains("새 까닭 077")));
        let k = key_for_seen(&key);
        assert!(s.store().setting(&k).unwrap().is_some());
        notice("카드 077 시험 알림".to_string());
        assert!(alerts(&s).iter().any(|x| x == "카드 077 시험 알림"));
        assert!(!alerts(&s).iter().any(|x| x == "카드 077 시험 알림"));
        drop("명령줄 까닭");
        let Response::BoardSync { view } = handle(&s, &SyncOp::Status) else {
            panic!("상태");
        };
        assert!(view.alerts.is_empty());
        let Response::BoardSync { view } = handle(&s, &SyncOp::Watch) else {
            panic!("보기");
        };
        assert!(
            view.alerts.iter().any(|x| x.contains("명령줄 까닭")),
            "{:?}",
            view.alerts
        );
    }

    fn key_for_seen(repo: &str) -> String {
        key(KEY_SEEN, repo)
    }

    #[test]
    fn 이_피시가_적은_노드만_이_피시_노드로_읽는다() {
        let (_tmp, s, c, repo, rk) = setup("작업판 노드 기록");
        let db = s.data_dir().map(dendra_core::paths::db_path).unwrap();
        let fresh = || {
            Board::synced(&repo, &c.place, &c.pc)
                .with_recorder(recorder(db.clone(), rk.clone()))
                .with_own_nodes(own_nodes(&s.store(), &rk))
        };
        let b = fresh();
        b.create(&new_card("내 카드"), "2026-12-20").unwrap();
        b.create(&new_card("남의 카드"), "2026-12-20").unwrap();
        let linked = b.link_node(1, 7, true, None, "2026-12-20").unwrap();
        assert_eq!(linked.cards[0].node_id, Some(7));
        assert!(
            own_nodes(&s.store(), &rk)
                .get(&7)
                .is_some_and(|c| c.contains(&1))
        );
        Board::synced(&repo, &c.place, &c.pc)
            .link_node(2, 7, true, None, "2026-12-20")
            .unwrap();
        let b = fresh();
        assert_eq!(b.get(1).unwrap().node_id, Some(7));
        assert_eq!(b.get(2).unwrap().node_id, None);
        assert_eq!(b.get(2).unwrap().workers, ["노드 7@?"]);
        s.store().remove_setting(&key(KEY_OWN, &rk)).unwrap();
        assert!(
            own_nodes(&s.store(), &rk)
                .get(&7)
                .is_some_and(|c| c.contains(&1))
        );
        renumber_own(&s.store(), &rk, 1, 5);
        let own = own_nodes(&s.store(), &rk);
        assert!(
            own.get(&7)
                .is_some_and(|c| c.contains(&5) && !c.contains(&1))
        );
    }

    #[test]
    fn 카드가_천이백_장일_때_겹친_카드를_옮겨_온다() {
        let (_tmp, s, c, repo, rk) = setup("작업판 천이백 장");
        let cards = c.place.join(paths::native(board::CARDS_DIR));
        std::fs::create_dir_all(&cards).unwrap();
        for n in 1..=1200u32 {
            std::fs::write(
                cards.join(format!("{n:03}-회사-카드.md")),
                format!(
                    "# {n:03} 회사 카드\n\n- 상태: 대기\n\n## 완료 조건\n- [ ] 하나\n\n## 기록\n"
                ),
            )
            .unwrap();
        }
        let gone = c.place.join(paths::native("board/comments/1201"));
        std::fs::create_dir_all(&gone).unwrap();
        std::fs::write(
            gone.join("20261220T010203Z-aaaaaaaa.md"),
            "- 쓴 사람: 김 대표\n- 때: 2026-12-20T01:02:03Z\n\n지운 카드의 댓글\n",
        )
        .unwrap();
        let far = c.place.join(paths::native("board/comments/2000"));
        std::fs::create_dir_all(&far).unwrap();
        std::fs::write(
            far.join("20261220T010203Z-aaaaaaaa.md"),
            "- 쓴 사람: 누구\n",
        )
        .unwrap();
        git(&c.place, &["add", "-A"]);
        git(&c.place, &["commit", "-q", "-m", "회사 카드"]);
        let text =
            "# 005 내 카드\n\n- 상태: 대기\n\n## 완료 조건\n- [ ] 하나\n\n## 기록\n".to_string();
        let body = serde_json::to_string(&Op::Import {
            title: "내 카드".into(),
            text,
        })
        .unwrap();
        let id = s
            .store()
            .add_board_op(&NewBoardOp {
                repo: &rk,
                card: 5,
                kind: "import",
                body: &body,
                who: "시험",
                node: None,
                today: "2026-12-20",
                state: "pending",
            })
            .unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let ops = s.store().board_ops(&rk, &["pending"]).unwrap();
        std::thread::scope(|sc| {
            sc.spawn(|| {
                let _ = tx.send(replay(&s, &c, &ops, true).unwrap());
            });
            let done = rx
                .recv_timeout(Duration::from_secs(120))
                .expect("번호를 정하다 끝나지 않았다");
            assert_eq!(done, [id]);
        });
        let b = Board::synced(&repo, &c.place, &c.pc);
        assert_eq!(b.get(1202).unwrap().title, "내 카드");
        assert!(b.get(1201).is_err());
        assert_eq!(b.get(5).unwrap().title, "회사 카드");
    }

    #[test]
    fn 오래된_줄을_지워도_이_피시_노드_기록은_남는다() {
        let (_tmp, s, c, repo, rk) = setup("작업판 줄 지우기 노드 기록");
        let db = s.data_dir().map(dendra_core::paths::db_path).unwrap();
        let b = Board::synced(&repo, &c.place, &c.pc).with_recorder(recorder(db, rk.clone()));
        b.create(&new_card("내 카드"), "2026-12-20").unwrap();
        b.link_node(1, 7, true, None, "2026-12-20").unwrap();
        let _ = s.store().remove_setting(&key(KEY_OWN, &rk));
        let ops = s.store().board_ops(&rk, &["pending", "turn_wait"]).unwrap();
        assert!(!ops.is_empty());
        for o in &ops {
            s.store().set_board_op_state(o.id, "pushed", None).unwrap();
        }
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(prune_old(&s.store(), 0).unwrap(), ops.len());
        assert!(
            s.store()
                .board_ops(&rk, &["pending", "turn_wait", "pushed", "dropped"])
                .unwrap()
                .is_empty()
        );
        let own = own_nodes(&s.store(), &rk);
        assert!(own.get(&7).is_some_and(|n| n.contains(&1)), "{own:?}");
        let b = Board::synced(&repo, &c.place, &c.pc).with_own_nodes(own);
        assert_eq!(b.get(1).unwrap().node_id, Some(7));
    }

    #[test]
    fn 작업_중_표시가_많으면_카드에_나온_피시와_최근_것을_먼저_본다() {
        let me = "00000001".to_string();
        let mut list: HashMap<String, String> = (0..150u32)
            .map(|i| (format!("{:08x}", 0x1000 + i), "h".to_string()))
            .collect();
        for pc in [&me, "ffffffff", "eeeeeeee"].map(|p| p.to_string()) {
            list.insert(pc, "h".into());
        }
        let on_cards: HashSet<String> = ["ffffffff".to_string()].into();
        let mut times: HashMap<String, i64> = HashMap::new();
        times.insert("eeeeeeee".into(), 2_000_000_000);
        times.insert(format!("{:08x}", 0x1000), 1_000_000_000);
        cap_presence(&mut list, &me, &on_cards, &times);
        assert_eq!(list.len(), MAX_PRESENCE_PCS + 1);
        for pc in [me.as_str(), "ffffffff", "eeeeeeee", "00001000"] {
            assert!(list.contains_key(pc), "{pc}");
        }
        let (_tmp, _s, c, repo, _rk) = setup("작업 중 표시 카드 PC");
        let b = Board::synced(&repo, &c.place, &c.pc);
        b.create(&new_card("카드"), "2026-12-20").unwrap();
        let file = c.place.join(paths::native(&b.get(1).unwrap().file));
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, text + "\n- 작업한 쪽: 노드 3@abcdef01\n").unwrap();
        assert!(card_pcs(&c).contains("abcdef01"));
    }

    #[test]
    fn 다시_적용한_새_카드도_댓글이_남은_번호만_건너뛴다() {
        let (_tmp, s, c, repo, rk) = setup("작업판 다시 적용 번호");
        let b = Board::synced(&repo, &c.place, &c.pc);
        b.create(&new_card("회사 카드"), "2026-12-20").unwrap();
        for n in ["002", "1000", "2000"] {
            let dir = c.place.join(paths::native(&format!("board/comments/{n}")));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join("20261220T010203Z-aaaaaaaa.md"),
                "- 쓴 사람: 누구\n",
            )
            .unwrap();
        }
        git(&c.place, &["add", "-A"]);
        git(&c.place, &["commit", "-q", "-m", "남은 댓글"]);
        let body = serde_json::to_string(&Op::Create {
            new: new_card("내 새 카드"),
            number: 2,
        })
        .unwrap();
        s.store()
            .add_board_op(&NewBoardOp {
                repo: &rk,
                card: 2,
                kind: "create",
                body: &body,
                who: "시험",
                node: None,
                today: "2026-12-20",
                state: "pending",
            })
            .unwrap();
        let ops = s.store().board_ops(&rk, &["pending"]).unwrap();
        assert_eq!(replay(&s, &c, &ops, true).unwrap().len(), 1);
        assert_eq!(b.numbers().unwrap(), [1, 3]);
        assert_eq!(b.get(3).unwrap().title, "내 새 카드");
    }

    #[test]
    fn 꾸민_이름의_댓글과_완료는_다른_피시에서_표시된다() {
        let (_tmp, s, c, repo, _rk) = setup("작업판 커밋 작성자");
        s.store()
            .set_setting(&key(KEY_ON, &c.repo_key), "1")
            .unwrap();
        git(&c.place, &["config", "user.name", "켤 때 이름"]);
        git(&repo, &["config", "user.name", "김 담당"]);
        let an = || git_out(&c.place, &["log", "-1", "--format=%an"]);
        let go = |to: &str, by: Option<&str>| {
            let mv = board::Move {
                to: to.into(),
                by: by.map(str::to_string),
                reason: None,
                waiting: None,
            };
            let b = board(&s).unwrap();
            let ch = b
                .move_card(2, &mv, "2026-12-20", &|_| Ok(Vec::new()))
                .unwrap();
            assert!(ch.commit.is_some(), "{:?}", ch.commit_error);
        };
        let b = board(&s).unwrap();
        b.create(&new_card("댓글 카드"), "2026-12-20").unwrap();
        b.create(&new_card("완료 카드"), "2026-12-20").unwrap();
        b.create(&new_card("정상 카드"), "2026-12-20").unwrap();
        assert_eq!(an(), "김 담당");
        let base = rev_parse(&c.place);
        b.comment(1, "이 대표", "승인합니다", "2026-12-20T01:02:03Z", &c.pc)
            .unwrap();
        assert_eq!(an(), "김 담당");
        b.comment(3, "김 담당", "정상", "2026-12-20T01:02:04Z", &c.pc)
            .unwrap();
        go("진행", Some("김 담당"));
        b.check(2, 1, true, "2026-12-20").unwrap();
        go("검토", None);
        go("완료", Some("이 대표"));
        git(&repo, &["config", "user.name", "김 새이름"]);
        board(&s)
            .unwrap()
            .comment(3, "김 새이름", "정상 둘", "2026-12-20T01:02:05Z", &c.pc)
            .unwrap();
        assert_eq!(an(), "김 새이름");
        git(&repo, &["config", "user.name", "김 담당"]);

        let check = |label: &str| {
            let tip = rev_parse(&c.place);
            let (_tmp2, s2, c2, _repo2, _rk2) = setup(label);
            let from = c.place.to_string_lossy().into_owned();
            git(&c2.place, &["fetch", "-q", &from, "HEAD"]);
            received(&s2, &c2, Some(&base), &tip);
            load_flags(&s2, &c2)
        };
        let flags = check("작업판 커밋 작성자 받는 쪽");
        let why = |n: u32| -> Vec<String> {
            flags
                .get(&n)
                .map(|l| l.iter().flat_map(|f| f.reasons.clone()).collect())
                .unwrap_or_default()
        };
        assert!(
            why(1)
                .iter()
                .any(|r| r.contains("이 대표") && r.contains("김 담당")),
            "{flags:?}"
        );
        assert!(
            why(2).iter().any(|r| r.contains("스스로 완료")),
            "{flags:?}"
        );
        assert!(why(3).is_empty(), "{flags:?}");

        let ops = s
            .store()
            .board_ops(&c.repo_key, &["pending"])
            .unwrap()
            .into_iter()
            .filter(|o| o.kind != "create")
            .collect::<Vec<_>>();
        assert!(ops.iter().any(|o| o.who == "이 대표"));
        git(&c.place, &["reset", "-q", "--hard", &base]);
        let ops: Vec<_> = ops.into_iter().filter(|o| o.who != "김 새이름").collect();
        assert_eq!(replay(&s, &c, &ops, false).unwrap().len(), ops.len());
        assert_eq!(
            git_out(&c.place, &["log", "--format=%an", &format!("{base}..HEAD")])
                .lines()
                .collect::<HashSet<_>>(),
            HashSet::from(["김 담당"])
        );
        let again = check("작업판 커밋 작성자 다시 적용");
        assert!(
            again.contains_key(&1) && again.contains_key(&2),
            "{again:?}"
        );
        assert!(!again.contains_key(&3), "{again:?}");
        assert_eq!(git_out(&c.place, &["config", "user.name"]), "켤 때 이름");
    }
}
