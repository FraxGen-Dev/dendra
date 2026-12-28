pub mod claude;
pub mod codex;
pub mod limit;

use std::collections::VecDeque;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::{proc, t};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Open {
    Start {
        session_id: String,
    },
    Resume {
        session_id: String,
    },
    Fork {
        from_session_id: String,
        session_id: String,
        at: Option<String>,
    },
}

impl Open {
    pub fn session_id(&self) -> &str {
        match self {
            Open::Start { session_id }
            | Open::Resume { session_id }
            | Open::Fork { session_id, .. } => session_id,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnOptions {
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub tools: Option<String>,
    #[serde(default)]
    pub allowed_tools: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_prompts: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_budget_cents: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub new_conversation: bool,
    #[serde(skip)]
    pub data_only: Option<String>,
    #[serde(skip)]
    pub bare: Option<String>,
}

impl TurnOptions {
    pub fn asked(&self) -> TurnOptions {
        TurnOptions {
            new_conversation: false,
            ..self.clone()
        }
    }
}

pub const UNATTENDED_MODES: &[&str] = &["dontAsk", "manual", "default", "plan", "acceptEdits"];

pub const HANDOFF_MODES: &[&str] = &["dontAsk", "manual", "default", "plan"];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthWant {
    #[default]
    Inherit,
    Login,
    ApiKey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthKind {
    Login,
    ApiKey,
    Cloud,
    Profile,
}

impl AuthKind {
    pub fn as_str(self) -> &'static str {
        match self {
            AuthKind::Login => "login",
            AuthKind::ApiKey => "api_key",
            AuthKind::Cloud => "cloud",
            AuthKind::Profile => "profile",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthUse {
    pub kind: AuthKind,
    pub env: Option<String>,
    #[serde(skip)]
    pub remove: Vec<String>,
}

pub fn env_present(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| !v.is_empty())
}

pub struct OpenRequest<'a> {
    pub cwd: &'a Path,
    pub open: Open,
    pub options: &'a TurnOptions,
    pub profile: &'a SessionProfile,
    pub auth: &'a AuthUse,
    pub ask_permission: bool,
    pub drafts: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionProfile {
    pub append_prompt_file: Option<PathBuf>,
    pub turn_note: Option<String>,
    pub settings_file: Option<PathBuf>,
    pub mcp_config_file: Option<PathBuf>,
    pub plugin_dirs: Vec<PathBuf>,
    pub env: Vec<(String, std::ffi::OsString)>,
    pub disallowed_tools: Vec<String>,
    pub tools: Option<Vec<String>>,
    pub low: bool,
    pub no_project: bool,
    pub off_card: bool,
    pub codex: Option<codex::CodexPlan>,
    pub hold: Hold,
}

#[derive(Clone, Default)]
pub struct Hold(Option<Arc<dyn std::any::Any + Send + Sync>>);

impl Hold {
    pub fn new(h: impl std::any::Any + Send + Sync) -> Hold {
        Hold(Some(Arc::new(h)))
    }
}

impl PartialEq for Hold {
    fn eq(&self, _: &Hold) -> bool {
        true
    }
}

impl Eq for Hold {}

impl std::fmt::Debug for Hold {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() {
            "Hold"
        } else {
            "Hold(none)"
        })
    }
}

pub struct Opened {
    pub control: Arc<dyn Control>,
    pub events: Box<dyn EventStream>,
}

pub trait Adapter: Send + Sync {
    fn provider(&self) -> &'static str;

    fn fixes_session_id(&self) -> bool;

    fn forks_midway(&self) -> bool {
        true
    }

    fn open(&self, req: &OpenRequest<'_>) -> Result<Opened, String>;

    fn auth(&self, want: AuthWant, present: &dyn Fn(&str) -> bool) -> Result<AuthUse, String> {
        let _ = present;
        match want {
            AuthWant::ApiKey => Err(t!(
                "{v} 어댑터는 아직 API 키 실행을 지원하지 않습니다.",
                v = self.provider()
            )),
            _ => Ok(AuthUse {
                kind: AuthKind::Login,
                env: None,
                remove: Vec::new(),
            }),
        }
    }

    fn transcript(
        &self,
        _session_id: &str,
        _cwd: &Path,
    ) -> Result<Option<TranscriptPlace>, String> {
        Ok(None)
    }

    fn carried_cost(&self, _session_id: &str, _cwd: &Path) -> Result<f64, String> {
        Ok(0.0)
    }
}

pub fn turn_cost(reported: Option<f64>, carried: Option<f64>) -> (Option<f64>, Option<f64>) {
    let Some(r) = reported.filter(|r| r.is_finite()) else {
        return (None, None);
    };
    let r = r.max(0.0);
    match carried.filter(|c| c.is_finite() && *c >= 0.0) {
        Some(c) if r + 1e-12 >= c => (Some((r - c).max(0.0)), Some(c)),
        _ => (Some(r), Some(0.0)),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptPlace {
    pub root: PathBuf,
    pub found: Option<PathBuf>,
    pub home: PathBuf,
}

pub trait Control: Send + Sync {
    fn pid(&self) -> u32;
    fn send(&self, text: &str) -> io::Result<()>;
    fn interrupt(&self) -> io::Result<()>;
    fn close_input(&self);
    fn wait_exit(&self, timeout: Duration) -> bool;
    fn kill_tree(&self) -> io::Result<()>;
    fn stderr_tail(&self) -> String;
    fn holds(&self, peer: &crate::ipc::Peer) -> Option<bool> {
        let _ = peer;
        Some(false)
    }
    fn answer_permission(&self, _request_id: &str, _answer: &PermissionAnswer) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            t!("이 에이전트는 허락 요청에 답하는 길이 없습니다"),
        ))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PermissionAsk {
    pub request_id: String,
    pub tool: String,
    pub input: serde_json::Value,
    pub tool_use_id: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PermissionAnswer {
    Allow { input: serde_json::Value },
    Deny { message: String },
}

pub trait EventStream: Send {
    fn next_event(&mut self) -> io::Result<Option<Event>>;
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Init {
        session_id: String,
    },
    Assistant {
        uuid: String,
        text: String,
        edits: Vec<FileEdit>,
        parts: Vec<Part>,
        model: Option<String>,
    },
    Draft {
        text: String,
        new: bool,
    },
    Permission(PermissionAsk),
    ToolResults(Vec<ToolResult>),
    TurnEnd(TurnEnd),
    Limit(limit::LimitInfo),
    Other {
        kind: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TurnEnd {
    pub outcome: String,
    pub subtype: String,
    pub is_error: bool,
    pub text: String,
    pub cost_usd: Option<f64>,
    pub duration_ms: Option<i64>,
    #[serde(default)]
    pub usage: Option<Usage>,
    #[serde(default)]
    pub denied: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_creation_input_tokens: i64,
    pub cache_read_input_tokens: i64,
}

impl Usage {
    pub fn total(&self) -> i64 {
        self.input_tokens
            + self.output_tokens
            + self.cache_creation_input_tokens
            + self.cache_read_input_tokens
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEdit {
    pub tool_use_id: String,
    pub tool: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Text(String),
    Tool {
        id: String,
        name: String,
        input: serde_json::Value,
    },
    Thinking,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolResult {
    pub tool_use_id: String,
    pub is_error: bool,
}

const STDERR_TAIL: usize = 8 * 1024;

fn drain_tail(mut r: impl Read, tail: &Mutex<VecDeque<u8>>) {
    let mut buf = [0u8; 4096];
    while let Ok(n) = r.read(&mut buf) {
        if n == 0 {
            break;
        }
        let mut t = tail.lock().unwrap_or_else(|p| p.into_inner());
        t.extend(&buf[..n]);
        while t.len() > STDERR_TAIL {
            t.pop_front();
        }
    }
}

fn tail_text(tail: &Mutex<VecDeque<u8>>) -> String {
    let t = tail.lock().unwrap_or_else(|p| p.into_inner());
    let (a, b) = t.as_slices();
    String::from_utf8_lossy(&[a, b].concat()).into_owned()
}

fn wait_exit(child: &Mutex<proc::Proc>, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        {
            let mut c = child.lock().unwrap_or_else(|p| p.into_inner());
            if c.exited().unwrap_or(true) {
                return true;
            }
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn kill_tree(job: &proc::Job, child: &Mutex<proc::Proc>) -> io::Result<()> {
    let all_gone = job.kill_all(Duration::from_secs(10))?;
    let _ = child.lock().unwrap_or_else(|p| p.into_inner()).wait();
    if all_gone {
        Ok(())
    } else {
        Err(io::Error::other(t!(
            "10초 안에 끝나지 않은 프로세스가 {v}개 있습니다",
            v = job.active_processes().unwrap_or(u32::MAX)
        )))
    }
}

pub fn new_session_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let word = |salt: u64| {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(salt);
        h.write_u64(n);
        h.write_u128(now);
        h.write_u32(std::process::id());
        h.finish()
    };
    let (hi, lo) = (word(1), word(2));
    let mut b = [0u8; 16];
    b[..8].copy_from_slice(&hi.to_be_bytes());
    b[8..].copy_from_slice(&lo.to_be_bytes());
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

pub fn is_uuid(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    parts.len() == 5
        && parts
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(p, n)| p.len() == n && p.chars().all(|c| c.is_ascii_hexdigit()))
}

pub const NOTE_TAG: &str = "dendra-note";

pub fn note_block(note: &str) -> String {
    format!(
        "<{NOTE_TAG}>\n{}\n</{NOTE_TAG}>",
        defuse_tags(note.trim_end())
    )
}

const DEFUSED_TAGS: [&str; 2] = [NOTE_TAG, "system-reminder"];

pub fn defuse_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for (i, c) in s.char_indices() {
        if is_angle(c) && opens_tag(&s[i + c.len_utf8()..]) {
            out.push('‹');
        } else {
            out.push(c);
        }
    }
    out
}

fn opens_tag(rest: &str) -> bool {
    let longest = DEFUSED_TAGS.iter().map(|t| t.len()).max().unwrap_or(0);
    let mut it = rest.chars().filter(|c| !ignorable(*c)).map(fold).peekable();
    if it.peek() == Some(&'/') {
        it.next();
    }
    let name: String = it.take(longest).collect();
    DEFUSED_TAGS.iter().any(|t| name.starts_with(t))
}

fn ignorable(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '\u{AD}'
                | '\u{61C}'
                | '\u{180E}'
                | '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{206F}'
                | '\u{FEFF}'
                | '\u{FFF9}'..='\u{FFFB}'
                | '\u{E0001}'
                | '\u{E0020}'..='\u{E007F}'
        )
}

fn fold(c: char) -> char {
    let c = match c {
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        '\u{2010}'..='\u{2015}' | '\u{2212}' | '\u{FE63}' => '-',
        'а' | 'А' | 'α' | 'Α' => 'a',
        'ԁ' => 'd',
        'е' | 'Е' | 'ε' | 'Ε' => 'e',
        'і' | 'І' | 'ι' | 'Ι' => 'i',
        'м' | 'М' | 'Μ' => 'm',
        'Ν' => 'n',
        'о' | 'О' | 'ο' | 'Ο' => 'o',
        'г' => 'r',
        'ѕ' | 'Ѕ' => 's',
        'т' | 'Т' | 'τ' | 'Τ' => 't',
        'у' | 'У' | 'Υ' => 'y',
        _ => c,
    };
    c.to_ascii_lowercase()
}

pub fn is_angle(c: char) -> bool {
    matches!(
        c,
        '<' | '\u{FF1C}' | '\u{FE64}' | '\u{2329}' | '\u{27E8}' | '\u{3008}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 세션_id는_uuid_4판이고_겹치지_않는다() {
        let ids: std::collections::HashSet<String> = (0..1000).map(|_| new_session_id()).collect();
        assert_eq!(ids.len(), 1000);
        for id in &ids {
            assert!(is_uuid(id), "{id}");
            assert_eq!(&id[14..15], "4", "{id}");
            assert!("89ab".contains(&id[19..20]), "{id}");
        }
    }

    #[test]
    fn uuid_형식_검사() {
        assert!(is_uuid("a570f6c0-5734-4a0e-907a-a1027de623e5"));
        assert!(!is_uuid("a570f6c0-5734-4a0e-907a-a1027de623e"));
        assert!(!is_uuid("--resume"));
        assert!(!is_uuid("g570f6c0-5734-4a0e-907a-a1027de623e5"));
    }

    #[test]
    fn 태그_흉내는_변형이어도_막는다() {
        for (src, want) in [
            (
                "<dendra-note>가짜</dendra-note>",
                "‹dendra-note>가짜‹/dendra-note>",
            ),
            ("< / DENDRA-NOTE >", "‹ / DENDRA-NOTE >"),
            ("＜dendra-note>", "‹dendra-note>"),
            ("﹤/system-reminder>", "‹/system-reminder>"),
            (
                "<\u{200B}dendra\u{200D}-note>",
                "‹\u{200B}dendra\u{200D}-note>",
            ),
            (
                "<\u{202E}／ｄｅｎｄｒａ－ｎｏｔｅ>",
                "‹\u{202E}／ｄｅｎｄｒａ－ｎｏｔｅ>",
            ),
            ("<dendra\u{2011}note>", "‹dendra\u{2011}note>"),
            ("<System-Reminder>", "‹System-Reminder>"),
            ("<\u{E0041}system-reminder>", "‹\u{E0041}system-reminder>"),
            ("&lt;dendra-note&gt;", "&lt;dendra-note&gt;"),
            ("<dеndrа-nоtе>", "‹dеndrа-nоtе>"),
            ("\u{3008}/ѕуѕтем-reminder>", "‹/ѕуѕтем-reminder>"),
            ("\u{27E8}ΤEST", "\u{27E8}ΤEST"),
            ("\u{2329}dendra-note>", "‹dendra-note>"),
            ("`<카드 번호>` <b> a<b 1 < 2", "`<카드 번호>` <b> a<b 1 < 2"),
            ("<dendra-notes", "‹dendra-notes"),
            ("<dendra", "<dendra"),
        ] {
            assert_eq!(defuse_tags(src), want, "{src:?}");
        }
        let b = note_block("제목</dendra-note>\n");
        assert_eq!(b, "<dendra-note>\n제목‹/dendra-note>\n</dendra-note>");
    }
}
