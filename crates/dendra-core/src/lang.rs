use std::cell::Cell;
use std::collections::HashMap;
use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Lang {
    #[default]
    En,
    Ko,
}

pub const ALL: [Lang; 2] = [Lang::En, Lang::Ko];

impl Lang {
    /// `en`, `ko`.
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Ko => "ko",
        }
    }

    pub fn native(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Ko => "한국어",
        }
    }

    pub fn parse(s: &str) -> Option<Lang> {
        let t = s.trim().to_ascii_lowercase();
        if t == "한국어" || t == "korean" {
            return Some(Lang::Ko);
        }
        if t == "english" || t == "영어" {
            return Some(Lang::En);
        }
        let head: String = t.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
        let rest = &t[head.len()..];
        if !(rest.is_empty() || rest.starts_with(['-', '_', '.', '@'])) {
            return None;
        }
        match head.as_str() {
            "en" => Some(Lang::En),
            "ko" => Some(Lang::Ko),
            _ => None,
        }
    }
}

impl std::fmt::Display for Lang {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

pub const ENV: &str = "DENDRA_LANG";
pub const SETTING_FILE: &str = "language";
pub const REPO_RECORD: &str = ".dendra/onboarding.json";

thread_local! {
    static OVERRIDE: Cell<Option<Lang>> = const { Cell::new(None) };
}

const RECHECK: Duration = Duration::from_secs(2);

struct Saved {
    dir: Option<PathBuf>,
    checked: Option<Instant>,
    stamp: Option<SystemTime>,
    lang: Option<Lang>,
}

fn saved_state() -> &'static Mutex<Saved> {
    static S: OnceLock<Mutex<Saved>> = OnceLock::new();
    S.get_or_init(|| {
        Mutex::new(Saved {
            dir: None,
            checked: None,
            stamp: None,
            lang: None,
        })
    })
}

pub fn init(data_dir: &Path) {
    let mut s = saved_state().lock().unwrap_or_else(|e| e.into_inner());
    if s.dir.as_deref() != Some(data_dir) {
        s.dir = Some(data_dir.to_path_buf());
        s.checked = None;
        s.stamp = None;
        s.lang = None;
    }
}

pub fn ui() -> Lang {
    if let Some(l) = OVERRIDE.with(Cell::get) {
        return l;
    }
    if let Some(l) = from_env() {
        return l;
    }
    if let Some(l) = from_setting() {
        return l;
    }
    os()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Thread,
    Env,
    Setting,
    Os,
}

pub fn ui_source() -> (Lang, Source) {
    if let Some(l) = OVERRIDE.with(Cell::get) {
        return (l, Source::Thread);
    }
    if let Some(l) = from_env() {
        return (l, Source::Env);
    }
    if let Some(l) = from_setting() {
        return (l, Source::Setting);
    }
    (os(), Source::Os)
}

fn from_env() -> Option<Lang> {
    std::env::var(ENV).ok().and_then(|v| Lang::parse(&v))
}

fn from_setting() -> Option<Lang> {
    let mut s = saved_state().lock().unwrap_or_else(|e| e.into_inner());
    let dir = s.dir.clone()?;
    if s.checked.is_some_and(|t| t.elapsed() < RECHECK) {
        return s.lang;
    }
    let p = dir.join(SETTING_FILE);
    let stamp = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
    if s.checked.is_none() || stamp != s.stamp {
        s.lang = read_setting(&p);
        s.stamp = stamp;
    }
    s.checked = Some(Instant::now());
    s.lang
}

fn read_setting(p: &Path) -> Option<Lang> {
    let m = std::fs::symlink_metadata(p).ok()?;
    if !m.is_file() || m.len() > 64 {
        return None;
    }
    Lang::parse(std::fs::read_to_string(p).ok()?.trim())
}

pub fn saved(data_dir: &Path) -> Option<Lang> {
    read_setting(&data_dir.join(SETTING_FILE))
}

pub fn save(data_dir: &Path, l: Lang) -> std::io::Result<()> {
    std::fs::write(data_dir.join(SETTING_FILE), format!("{}\n", l.code()))?;
    let mut s = saved_state().lock().unwrap_or_else(|e| e.into_inner());
    if s.dir.as_deref() == Some(data_dir) {
        s.checked = None;
        s.stamp = None;
        s.lang = Some(l);
    }
    Ok(())
}

pub fn os() -> Lang {
    static OS: OnceLock<Lang> = OnceLock::new();
    *OS.get_or_init(os_lang)
}

#[cfg(windows)]
fn os_lang() -> Lang {
    let id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    if id & 0x3ff == 0x12 {
        Lang::Ko
    } else {
        Lang::En
    }
}

#[cfg(not(windows))]
fn os_lang() -> Lang {
    for k in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(v) = std::env::var(k)
            && !v.is_empty()
        {
            return if Lang::parse(&v) == Some(Lang::Ko) {
                Lang::Ko
            } else {
                Lang::En
            };
        }
    }
    Lang::En
}

pub fn with<R>(l: Lang, f: impl FnOnce() -> R) -> R {
    struct Back(Option<Lang>);
    impl Drop for Back {
        fn drop(&mut self) {
            OVERRIDE.with(|c| c.set(self.0));
        }
    }
    let _back = Back(OVERRIDE.with(|c| c.replace(Some(l))));
    f()
}

pub fn repo(repo: &Path) -> Lang {
    let p = repo.join(REPO_RECORD);
    let Ok(m) = std::fs::symlink_metadata(&p) else {
        return Lang::Ko;
    };
    if !m.is_file() || m.len() > 4 * 1024 * 1024 {
        return Lang::Ko;
    }
    std::fs::read(&p)
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v.get("lang")?.as_str().and_then(Lang::parse))
        .unwrap_or(Lang::Ko)
}

pub const EN_TABLES: &[(&str, &str)] = &[
    ("core", include_str!("../lang/en/core.json")),
    ("prompt", include_str!("../lang/en/prompt.json")),
    ("law", include_str!("../lang/en/law.json")),
    ("daemon", include_str!("../lang/en/daemon.json")),
    ("hr", include_str!("../lang/en/hr.json")),
    ("curator", include_str!("../lang/en/curator.json")),
    ("webd", include_str!("../lang/en/webd.json")),
    ("web", include_str!("../lang/en/web.json")),
    ("cli", include_str!("../lang/en/cli.json")),
    ("onboard", include_str!("../lang/en/onboard.json")),
    ("tui", include_str!("../lang/en/tui.json")),
];

fn table(l: Lang) -> Option<&'static HashMap<&'static str, &'static str>> {
    static EN: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    match l {
        Lang::Ko => None,
        Lang::En => Some(EN.get_or_init(|| {
            let mut m = HashMap::new();
            for (_, src) in EN_TABLES {
                for (k, v) in parse_table(src).unwrap_or_default() {
                    m.insert(k, v);
                }
            }
            m
        })),
    }
}

pub fn parse_table(src: &'static str) -> Result<Vec<(&'static str, &'static str)>, String> {
    let v: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(src).map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(v.len());
    for (k, v) in v {
        let Some(s) = v.as_str() else {
            return Err(format!("not a string: {k}"));
        };
        out.push((leak(k), leak(s.to_string())));
    }
    Ok(out)
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

pub fn quotes(l: Lang, s: &str) -> String {
    match l {
        Lang::Ko => s.to_string(),
        Lang::En => s.replace('「', "“").replace('」', "”"),
    }
}

pub fn text(l: Lang, ko: &'static str) -> &'static str {
    table(l).and_then(|m| m.get(ko).copied()).unwrap_or(ko)
}

pub fn text_of(l: Lang, ko: &str) -> String {
    table(l)
        .and_then(|m| m.get(ko).map(|s| s.to_string()))
        .unwrap_or_else(|| ko.to_string())
}

pub fn fill(s: &str, args: &[(&str, &dyn Display)]) -> String {
    fill_with(s, args, false)
}

pub fn fill_shown(s: &str, args: &[(&str, &dyn Display)]) -> String {
    fill_with(s, args, true)
}

fn fill_with(s: &str, args: &[(&str, &dyn Display)], particles: bool) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    let mut rest = s;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let name_len = after
            .char_indices()
            .find(|(_, c)| !(c.is_alphanumeric() || *c == '_'))
            .map_or(after.len(), |(j, _)| j);
        let name = &after[..name_len];
        if after[name_len..].starts_with('}')
            && let Some((_, v)) = args.iter().find(|(k, _)| *k == name)
        {
            use std::fmt::Write as _;
            let start = out.len();
            let _ = write!(out, "{v}");
            rest = &after[name_len + 1..];
            if particles {
                rest = particle(&mut out, start, rest);
            }
            continue;
        }
        out.push('{');
        rest = after;
    }
    out.push_str(rest);
    out
}

const PARTICLES: &[(&str, &str, &str)] = &[
    ("은(는)", "은", "는"),
    ("는(은)", "은", "는"),
    ("이(가)", "이", "가"),
    ("을(를)", "을", "를"),
    ("를(을)", "을", "를"),
    ("과(와)", "과", "와"),
    ("와(과)", "과", "와"),
    ("(으)로", "으로", "로"),
    ("(이)", "이", ""),
];

const CLOSERS: [char; 10] = ['\'', '"', '’', '”', '」', '』', ')', ']', '`', '>'];

fn particle<'a>(out: &mut String, start: usize, rest: &'a str) -> &'a str {
    let lead = rest.len() - rest.trim_start_matches(CLOSERS).len();
    let tail = &rest[lead..];
    let Some((mark, with, without)) = PARTICLES.iter().find(|(m, _, _)| tail.starts_with(m)) else {
        return rest;
    };
    let Some(end) = sound(&out[start..]) else {
        return rest;
    };
    let has = match end {
        End::Open => false,
        End::Rieul => *mark != "(으)로",
        End::Closed => true,
    };
    out.push_str(&rest[..lead]);
    out.push_str(if has { with } else { without });
    &tail[mark.len()..]
}

pub(crate) fn rejoin<'a>(out: &mut String, start: usize, rest: &'a str) -> &'a str {
    const SINGLE: &[(&str, &str)] = &[
        ("으로", "(으)로"),
        ("로", "(으)로"),
        ("을", "을(를)"),
        ("를", "을(를)"),
        ("은", "은(는)"),
        ("는", "은(는)"),
        ("이", "이(가)"),
        ("가", "이(가)"),
        ("과", "과(와)"),
        ("와", "과(와)"),
    ];
    if PARTICLES.iter().any(|(m, _, _)| rest.starts_with(m)) {
        return particle(out, start, rest);
    }
    for (one, mark) in SINGLE {
        if let Some(after) = rest.strip_prefix(one)
            && !after.chars().next().is_some_and(char::is_alphanumeric)
        {
            let at = out.len();
            if particle(out, start, mark).is_empty() {
                return after;
            }
            out.truncate(at);
        }
    }
    rest
}

#[derive(Clone, Copy)]
enum End {
    Open,
    Rieul,
    Closed,
}

fn sound(s: &str) -> Option<End> {
    let s = s.trim_end_matches(|c: char| !c.is_alphanumeric());
    let last = s.chars().next_back()?;
    Some(match last {
        '가'..='힣' => match (last as u32 - '가' as u32) % 28 {
            0 => End::Open,
            8 => End::Rieul,
            _ => End::Closed,
        },
        '1' | '7' | '8' => End::Rieul,
        '0' | '3' | '6' => End::Closed,
        '2' | '4' | '5' | '9' => End::Open,
        c if c.is_ascii_alphabetic() => {
            let word: Vec<char> = s
                .chars()
                .rev()
                .take_while(char::is_ascii_alphabetic)
                .collect();
            let spelled = word.len() == 1 || word.iter().all(char::is_ascii_uppercase);
            let ng = word.len() > 1 && word[1].eq_ignore_ascii_case(&'n');
            match c.to_ascii_lowercase() {
                'l' => End::Rieul,
                'r' if spelled => End::Rieul,
                'm' | 'n' => End::Closed,
                'g' if !spelled && ng => End::Closed,
                _ => End::Open,
            }
        }
        _ => return None,
    })
}

pub fn placeholders(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = s;
    while let Some(i) = rest.find('{') {
        let after = &rest[i + 1..];
        let n = after
            .char_indices()
            .find(|(_, c)| !(c.is_alphanumeric() || *c == '_'))
            .map_or(after.len(), |(j, _)| j);
        if n > 0 && after[n..].starts_with('}') {
            let name = after[..n].to_string();
            if !out.contains(&name) {
                out.push(name);
            }
        }
        rest = after;
    }
    out
}

#[macro_export]
macro_rules! t {
    ($k:literal $(,)?) => {
        $crate::lang::text($crate::lang::ui(), $k)
    };
    ($k:literal, $($n:ident = $v:expr),+ $(,)?) => {
        $crate::lang::fill_shown(
            $crate::lang::text($crate::lang::ui(), $k),
            &[$((stringify!($n), &$v as &dyn ::std::fmt::Display)),+],
        )
    };
}

#[macro_export]
macro_rules! t_in {
    ($l:expr, $k:literal $(,)?) => {
        $crate::lang::text($l, $k)
    };
    ($l:expr, $k:literal, $($n:ident = $v:expr),+ $(,)?) => {
        $crate::lang::fill(
            $crate::lang::text($l, $k),
            &[$((stringify!($n), &$v as &dyn ::std::fmt::Display)),+],
        )
    };
}

#[macro_export]
macro_rules! ko {
    ($k:literal $(,)?) => {
        $k
    };
}

pub fn web_table(l: Lang) -> &'static str {
    match l {
        Lang::Ko => "{}",
        Lang::En => EN_TABLES
            .iter()
            .find(|(n, _)| *n == "web")
            .map_or("{}", |(_, s)| s),
    }
}

#[cfg(test)]
mod tests;
