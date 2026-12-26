use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use dendra_core::t;
use serde::Serialize;

use crate::install::{self, Plan};

pub const TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Item {
    pub id: &'static str,
    pub name: &'static str,
    pub required: bool,
    pub state: State,
    pub version: Option<String>,
    pub detail: String,
    pub url: &'static str,
    pub service: Option<String>,
    pub install: Option<Plan>,
    pub login: Option<Plan>,
    pub can_set: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Ok,
    Missing,
    Login,
    Unknown,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ran {
    Exit(i32, Option<String>),
    Failed(String),
}

pub trait Runner: Sync {
    fn run(&self, exe: &Path, args: &[&str], want_out: bool) -> Ran;
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scope {
    pub repo: Option<PathBuf>,
    pub services: Vec<(String, PathBuf)>,
}

#[derive(Debug, Clone, Default)]
pub struct Env {
    pub path: OsString,
    pub pathext: String,
    pub appdata: Option<PathBuf>,
    pub home: Option<PathBuf>,
    pub localappdata: Option<PathBuf>,
    pub claude: Option<PathBuf>,
    pub codex: Option<PathBuf>,
    pub system_root: Option<PathBuf>,
    pub test_installers: Option<PathBuf>,
}

impl Env {
    pub fn current() -> Env {
        let var = |k: &str| {
            std::env::var_os(k)
                .filter(|p| !p.is_empty())
                .map(PathBuf::from)
        };
        Env {
            path: std::env::var_os("PATH").unwrap_or_default(),
            pathext: std::env::var("PATHEXT").unwrap_or_default(),
            appdata: var("APPDATA"),
            home: var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }),
            localappdata: var("LOCALAPPDATA"),
            claude: var(dendra_core::adapter::claude::ENV_EXE),
            codex: var(dendra_core::adapter::codex::ENV_EXE),
            system_root: var("SystemRoot"),
            test_installers: if cfg!(debug_assertions) {
                var(install::ENV_TEST_INSTALLERS).filter(|p| p.is_absolute())
            } else {
                None
            },
        }
    }

    fn exts(&self) -> Vec<String> {
        if !cfg!(windows) {
            return vec![String::new()];
        }
        let allowed = [".exe", ".cmd", ".bat", ".com"];
        let v: Vec<String> = self
            .pathext
            .split(';')
            .map(|e| e.trim().to_ascii_lowercase())
            .filter(|e| allowed.contains(&e.as_str()))
            .collect();
        if v.is_empty() {
            vec![".exe".into(), ".cmd".into()]
        } else {
            v
        }
    }

    fn in_dir(&self, dir: &Path, name: &str) -> Option<PathBuf> {
        self.exts()
            .iter()
            .map(|e| dir.join(format!("{name}{e}")))
            .find(|p| p.is_file())
    }

    pub fn which(&self, name: &str) -> Option<PathBuf> {
        std::env::split_paths(&self.path)
            .filter(|d| d.is_absolute())
            .find_map(|d| self.in_dir(&d, name))
    }

    /// WinGet).
    fn adapter_claude(&self) -> Result<PathBuf, String> {
        if cfg!(windows) {
            use dendra_core::adapter::claude::{ExeSearch, find_exe};
            return find_exe(&ExeSearch {
                explicit: self.claude.clone(),
                home: self.home.clone(),
                appdata: self.appdata.clone(),
                path: self.path.clone(),
                localappdata: self.localappdata.clone(),
            })
            .map(|(p, _)| p);
        }
        match &self.claude {
            Some(p) if p.is_file() => Ok(p.clone()),
            Some(p) => Err(t!("없는 파일: {path}", path = p.display())),
            None => self
                .which("claude")
                .ok_or(t!("PATH에 claude가 없습니다").into()),
        }
    }

    fn codex(&self) -> Option<PathBuf> {
        if cfg!(windows) || self.codex.is_some() {
            use dendra_core::adapter::{claude::ExeSearch, codex::find_exe};
            let found = find_exe(&ExeSearch {
                explicit: self.codex.clone(),
                home: self.home.clone(),
                appdata: self.appdata.clone(),
                path: self.path.clone(),
                localappdata: self.localappdata.clone(),
            });
            if found.is_ok() || self.codex.is_some() {
                return found.ok();
            }
        }
        self.which("codex").or_else(|| {
            if !cfg!(windows) {
                return None;
            }
            let local = self.localappdata.as_ref()?;
            self.in_dir(&local.join(r"Programs\OpenAI\Codex\bin"), "codex")
                .or_else(|| dendra_core::adapter::claude::winget_exe(local, "codex"))
        })
    }
}

impl install::Find for Env {
    fn installer(&self, name: &str) -> Option<PathBuf> {
        if let Some(dir) = &self.test_installers {
            return self.in_dir(dir, name);
        }
        install::system_installer(
            name,
            self.system_root.as_deref(),
            self.localappdata.as_deref(),
        )
    }
}

const GIT_URL: &str = "https://git-scm.com/downloads/win";
const CLAUDE_URL: &str = "https://code.claude.com/docs/en/setup";
const CODEX_URL: &str = "https://developers.openai.com/codex/cli";
const GH_URL: &str = "https://cli.github.com/";
const GLAB_URL: &str = "https://docs.gitlab.com/cli/";

pub fn check(env: &Env, run: &dyn Runner, scope: &Scope) -> Vec<Item> {
    std::thread::scope(|s| {
        let git = s.spawn(|| git(env, run, scope));
        let claude = s.spawn(|| claude(env, run));
        let codex = s.spawn(|| codex(env, run));
        let gh = s.spawn(|| gh(env, run));
        let glab = s.spawn(|| glab(env, run));
        let mut v = git.join().unwrap_or_default();
        for h in [claude, codex, gh, glab] {
            if let Ok(i) = h.join() {
                v.push(i);
            }
        }
        v
    })
}

fn item(id: &'static str, name: &'static str, required: bool, url: &'static str) -> Item {
    Item {
        id,
        name,
        required,
        state: State::Missing,
        version: None,
        detail: String::new(),
        url,
        service: None,
        install: None,
        login: None,
        can_set: false,
    }
}

fn version(run: &dyn Runner, exe: &Path) -> Result<Option<String>, String> {
    match run.run(exe, &["--version"], true) {
        Ran::Exit(0, line) => Ok(line),
        Ran::Exit(code, _) => Err(t!("판 명령이 끝 코드 {code}로 끝났습니다", code = code)),
        Ran::Failed(why) => Err(why),
    }
}

fn missing(mut it: Item, env: &Env) -> Item {
    it.state = State::Missing;
    it.install = install::install_plan(it.id, env);
    it
}

fn git(env: &Env, run: &dyn Runner, scope: &Scope) -> Vec<Item> {
    let mut g = item("git", "git", true, GIT_URL);
    let mut id = item("git_identity", t!("기록 이름"), true, "");
    let Some(exe) = env.which("git") else {
        g.detail = t!("카드와 회사 지식의 내력을 남기는 도구입니다.").into();
        id.state = State::Unknown;
        id.detail = t!("git을 깐 뒤에 확인합니다.").into();
        return vec![missing(g, env), id];
    };
    match version(run, &exe) {
        Ok(v) => {
            g.state = State::Ok;
            g.version = v;
            g.detail = t!("카드와 회사 지식의 내력을 남깁니다.").into();
        }
        Err(why) => {
            g.state = State::Error;
            g.detail = t!(
                "찾았지만 확인하지 못했습니다({why}). 다시 확인을 누르십시오.",
                why = why
            );
        }
    }
    let known = |dir: Option<&str>| {
        ["GIT_AUTHOR_IDENT", "GIT_COMMITTER_IDENT"].iter().all(|v| {
            let args: Vec<&str> = match dir {
                Some(d) => vec!["-C", d, "var", v],
                None => vec!["var", v],
            };
            matches!(run.run(&exe, &args, false), Ran::Exit(0, _))
        })
    };
    let dir = scope.repo.as_deref().and_then(Path::to_str);
    let ok = known(dir);
    if dir.is_some() {
        id.name = t!("기록 이름 · 지식 저장소");
    }
    (id.state, id.detail) = match (ok, dir.is_some()) {
        (true, _) => (
            State::Ok,
            t!("카드와 회사 지식이 바뀔 때 이 이름이 남습니다.").into(),
        ),
        (false, false) => (
            State::Missing,
            t!("처음 설정의 마지막 단계에서 적습니다.").into(),
        ),
        (false, true) => (
            State::Missing,
            t!("카드를 만들고 옮길 때 남길 이름과 메일입니다. 이 저장소에만 적습니다.").into(),
        ),
    };
    id.can_set = id.state == State::Missing && dir.is_some();
    let mut v = vec![g, id];
    for (name, path) in &scope.services {
        let Some(d) = path.to_str().filter(|_| path.is_dir()) else {
            continue;
        };
        if known(Some(d)) {
            continue;
        }
        let mut c = item("code_identity", t!("기록 이름"), true, "");
        c.service = Some(name.clone());
        c.detail =
            t!("에이전트가 이 코드 저장소에 커밋할 때 씁니다. 이 저장소에만 적습니다.").into();
        c.can_set = true;
        v.push(c);
    }
    v
}

pub(crate) fn login(run: &dyn Runner, exe: &Path, args: &[&str]) -> Option<bool> {
    match run.run(exe, args, false) {
        Ran::Exit(0, _) => Some(true),
        Ran::Exit(_, _) => Some(false),
        Ran::Failed(_) => None,
    }
}

fn claude(env: &Env, run: &dyn Runner) -> Item {
    let mut c = item("claude", "Claude Code", true, CLAUDE_URL);
    let exe = match env.adapter_claude() {
        Ok(exe) => exe,
        Err(_) => {
            c.detail = t!("카드 일을 하는 에이전트. Claude 구독이나 API 키가 필요합니다.").into();
            return missing(c, env);
        }
    };
    match version(run, &exe) {
        Ok(v) => c.version = v,
        Err(why) => {
            c.state = State::Error;
            c.detail = t!("찾았지만 확인하지 못했습니다({why}).", why = why);
            return c;
        }
    }
    match login(
        run,
        &exe,
        install::status_args("claude").unwrap_or_default(),
    ) {
        Some(true) => {
            c.state = State::Ok;
            c.detail = t!("로그인했습니다.").into();
        }
        Some(false) => {
            c.state = State::Login;
            c.detail = t!("브라우저로 로그인합니다.").into();
            c.login = install::login_plan("claude", &exe);
        }
        None => {
            c.state = State::Error;
            c.detail = t!("로그인 상태 명령이 끝나지 않았습니다.").into();
        }
    }
    c
}

#[allow(clippy::too_many_arguments)]
fn optional(
    env: &Env,
    run: &dyn Runner,
    mut it: Item,
    exe: Option<PathBuf>,
    status: &[&str],
    use_for: &str,
    login_hint: &str,
    known_exit: bool,
) -> Item {
    let Some(exe) = exe else {
        it.detail = use_for.into();
        return missing(it, env);
    };
    match version(run, &exe) {
        Ok(v) => it.version = v,
        Err(why) => {
            it.state = State::Error;
            it.detail = t!("찾았지만 확인하지 못했습니다({why}).", why = why);
            return it;
        }
    }
    match login(run, &exe, status) {
        Some(true) => {
            it.state = State::Ok;
            it.detail = t!("로그인했습니다.").into();
        }
        Some(false) if known_exit => {
            it.state = State::Login;
            it.detail = login_hint.into();
            it.login = install::login_plan(it.id, &exe);
        }
        Some(false) => {
            it.state = State::Unknown;
            it.detail = t!("로그인했는지 확인하지 못했습니다.").into();
            it.login = install::login_plan(it.id, &exe);
        }
        None => {
            it.state = State::Error;
            it.detail = t!("로그인 상태 명령이 끝나지 않았습니다.").into();
        }
    }
    it
}

fn codex(env: &Env, run: &dyn Runner) -> Item {
    optional(
        env,
        run,
        item("codex", "Codex", false, CODEX_URL),
        env.codex(),
        install::status_args("codex").unwrap_or_default(),
        t!("OpenAI 에이전트. 쓰지 않으면 없어도 됩니다."),
        t!("브라우저로 로그인합니다."),
        true,
    )
}

fn gh(env: &Env, run: &dyn Runner) -> Item {
    optional(
        env,
        run,
        item("gh", "GitHub CLI(gh)", false, GH_URL),
        env.which("gh"),
        install::status_args("gh").unwrap_or_default(),
        t!("회사 저장소를 GitHub에 둘 때 씁니다."),
        t!("브라우저로 로그인합니다."),
        true,
    )
}

fn glab(env: &Env, run: &dyn Runner) -> Item {
    optional(
        env,
        run,
        item("glab", "GitLab CLI(glab)", false, GLAB_URL),
        env.which("glab"),
        install::status_args("glab").unwrap_or_default(),
        t!("회사 저장소를 GitLab에 둘 때 씁니다."),
        t!("브라우저로 로그인합니다."),
        false,
    )
}

pub struct System;

impl Runner for System {
    fn run(&self, exe: &Path, args: &[&str], want_out: bool) -> Ran {
        run_with(exe, args, want_out, TIMEOUT)
    }
}

fn run_with(exe: &Path, args: &[&str], want_out: bool, timeout: Duration) -> Ran {
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(if want_out {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stderr(Stdio::null());
    for (k, _) in std::env::vars_os() {
        if k.to_str()
            .is_some_and(dendra_core::adapter::claude::is_parent_session_var)
        {
            cmd.env_remove(&k);
        }
    }
    let (mut child, job) = match dendra_core::proc::spawn_in_job(&mut cmd) {
        Ok(x) => x,
        Err(e) => return Ran::Failed(t!("띄우지 못했습니다: {e}", e = e)),
    };
    let reader = child.stdout.take().map(|mut out| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = (&mut out).take(4096).read_to_end(&mut buf);
            let mut sink = [0u8; 4096];
            while matches!(out.read(&mut sink), Ok(n) if n > 0) {}
            buf
        })
    });
    let end = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(20)),
            _ => break None,
        }
    };
    let Some(status) = status else {
        let _ = job.kill_all(Duration::from_secs(2));
        let _ = child.kill();
        let _ = child.wait();
        return Ran::Failed(t!(
            "{secs}초 안에 끝나지 않았습니다",
            secs = timeout.as_secs()
        ));
    };
    drop(job);
    let line = reader
        .and_then(|h| h.join().ok())
        .and_then(|b| first_line(&b));
    Ran::Exit(status.code().unwrap_or(-1), line)
}

fn first_line(b: &[u8]) -> Option<String> {
    let t = String::from_utf8_lossy(b);
    let l = t.lines().map(str::trim).find(|l| !l.is_empty())?;
    Some(l.chars().take(120).collect())
}

#[cfg(test)]
fn env_with(path: &std::ffi::OsStr, appdata: Option<PathBuf>) -> Env {
    Env {
        path: path.to_os_string(),
        pathext: ".COM;.EXE;.BAT;.CMD;.VBS;.JS".into(),
        appdata,
        ..Env::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Fake {
        calls: Mutex<Vec<String>>,
        answer: fn(&str, &[&str]) -> Ran,
    }

    impl Runner for Fake {
        fn run(&self, exe: &Path, args: &[&str], want_out: bool) -> Ran {
            let name = exe.file_stem().unwrap().to_string_lossy().to_string();
            self.calls
                .lock()
                .unwrap()
                .push(format!("{name} {} {want_out}", args.join(" ")));
            (self.answer)(&name, args)
        }
    }

    fn temp(tag: &str) -> (crate::scratch::Scratch, PathBuf) {
        let top = crate::scratch::Scratch::new(&format!("점검표 {tag}"));
        let d = top.join("가짜 도구 폴더");
        std::fs::create_dir_all(&d).unwrap();
        (top, d)
    }

    fn fake_tool(dir: &Path, name: &str, win_ext: &str) {
        let file = if cfg!(windows) {
            format!("{name}{win_ext}")
        } else {
            name.to_string()
        };
        std::fs::write(dir.join(file), b"").unwrap();
    }

    fn in_repo(repo: &Path) -> Scope {
        Scope {
            repo: Some(repo.to_path_buf()),
            services: vec![],
        }
    }

    fn get<'a>(v: &'a [Item], id: &str) -> &'a Item {
        v.iter().find(|i| i.id == id).unwrap()
    }

    #[test]
    fn 아무것도_없으면_빠졌다고_보이고_공식_주소를_준다() {
        let (_tmp, dir) = temp("빈");
        let env = env_with(dir.as_os_str(), Some(dir.clone()));
        let f = Fake {
            calls: Mutex::new(Vec::new()),
            answer: |_, _| Ran::Exit(0, None),
        };
        let v = check(&env, &f, &Scope::default());
        assert_eq!(
            v.iter().map(|i| i.id).collect::<Vec<_>>(),
            ["git", "git_identity", "claude", "codex", "gh", "glab"]
        );
        for i in &v {
            assert_eq!(
                i.url.starts_with("https://"),
                i.id != "git_identity",
                "{i:?}"
            );
            assert!(!i.detail.is_empty(), "{i:?}");
        }
        assert_eq!(get(&v, "git").state, State::Missing);
        assert_eq!(get(&v, "claude").state, State::Missing);
        assert!(get(&v, "claude").required && !get(&v, "codex").required);
        assert!(f.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn 상태_명령은_출력을_받지_않고_끝_코드만_본다() {
        let (_tmp, dir) = temp("있음");
        for (n, ext) in [
            ("git", ".exe"),
            ("codex", ".cmd"),
            ("gh", ".exe"),
            ("glab", ".exe"),
        ] {
            fake_tool(&dir, n, ext);
        }
        std::fs::write(dir.join("claude"), b"#!/bin/sh").unwrap();
        #[cfg(windows)]
        {
            let npm = dir.join("npm");
            std::fs::create_dir_all(npm.join(r"node_modules\@anthropic-ai\claude-code\bin"))
                .unwrap();
            std::fs::write(
                npm.join(r"node_modules\@anthropic-ai\claude-code\bin\claude.exe"),
                b"",
            )
            .unwrap();
            std::fs::write(
                npm.join("claude.cmd"),
                "@ECHO off\r\n\"%dp0%\\node_modules\\@anthropic-ai\\claude-code\\bin\\claude.exe\"   %*\r\n",
            )
            .unwrap();
        }
        let env = env_with(dir.as_os_str(), Some(dir.clone()));
        let f = Fake {
            calls: Mutex::new(Vec::new()),
            answer: |name, args| match (name, args) {
                (_, ["--version"]) => Ran::Exit(0, Some(format!("{name} 1.2.3"))),
                ("git", ["var", "GIT_COMMITTER_IDENT"]) => Ran::Exit(128, None),
                ("git", _) => Ran::Exit(0, None),
                ("claude", ["auth", "status"]) => Ran::Exit(0, None),
                ("codex", ["login", "status"]) => Ran::Exit(1, None),
                ("gh", _) => Ran::Exit(1, None),
                ("glab", _) => Ran::Exit(1, None),
                _ => Ran::Failed("?".into()),
            },
        };
        let v = check(&env, &f, &Scope::default());
        assert_eq!(get(&v, "git").state, State::Ok);
        assert_eq!(get(&v, "git").version.as_deref(), Some("git 1.2.3"));
        assert_eq!(get(&v, "git_identity").state, State::Missing);
        assert_eq!(get(&v, "claude").state, State::Ok);
        assert_eq!(get(&v, "codex").state, State::Login);
        assert_eq!(get(&v, "gh").state, State::Login);
        assert_eq!(get(&v, "glab").state, State::Unknown);
        let calls = f.calls.lock().unwrap().clone();
        for c in &calls {
            let out = c.ends_with(" true");
            assert_eq!(out, c.contains("--version"), "판 명령만 출력을 받는다: {c}");
        }
        assert!(
            calls.contains(&"claude auth status false".to_string()),
            "{calls:?}"
        );
        assert!(
            calls.contains(&"codex login status false".to_string()),
            "{calls:?}"
        );
        assert!(
            calls.contains(&"gh auth status false".to_string()),
            "{calls:?}"
        );
        assert!(
            calls.contains(&"glab auth status false".to_string()),
            "{calls:?}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn 공식_설치_프로그램으로_깐_claude도_찾아_쓴다() {
        let (_tmp, dir) = temp("네이티브");
        let home = dir.join("박 대표");
        std::fs::create_dir_all(home.join(r".local\bin")).unwrap();
        std::fs::write(home.join(r".local\bin\claude.exe"), b"").unwrap();
        let env = Env {
            home: Some(home.clone()),
            ..env_with(dir.as_os_str(), Some(dir.join("없는 appdata")))
        };
        let f = Fake {
            calls: Mutex::new(Vec::new()),
            answer: |name, args| match (name, args) {
                ("claude", ["auth", "status"]) => Ran::Exit(1, None),
                _ => Ran::Exit(0, Some("2.1.400 (Claude Code)".into())),
            },
        };
        let v = check(&env, &f, &Scope::default());
        let c = get(&v, "claude");
        assert_eq!(c.state, State::Login, "{c:?}");
        assert!(c.install.is_none());
        let l = c.login.as_ref().unwrap();
        assert_eq!(
            l.program.as_deref(),
            Some(home.join(r".local\bin\claude.exe").as_path())
        );
        assert_eq!(l.args, ["auth", "login"]);
        std::fs::remove_dir_all(home.join(".local")).unwrap();
        std::fs::write(dir.join("claude.exe"), b"").unwrap();
        let v = check(&env, &f, &Scope::default());
        assert_eq!(get(&v, "claude").state, State::Login);
    }

    #[test]
    fn 지식_저장소가_연결되면_이름과_메일은_그_저장소에서_본다() {
        let (_tmp, dir) = temp("저장소");
        fake_tool(&dir, "git", ".exe");
        let env = env_with(dir.as_os_str(), Some(dir.clone()));
        let repo = PathBuf::from(r"C:\Users\박 대표\Documents\가나 상회 지식 저장소");
        let f = Fake {
            calls: Mutex::new(Vec::new()),
            answer: |_, args| match args {
                ["--version"] => Ran::Exit(0, Some("git version 2".into())),
                ["-C", _, "var", _] => Ran::Exit(0, None),
                ["var", _] => Ran::Exit(128, None),
                _ => Ran::Failed("?".into()),
            },
        };
        let before = check(&env, &f, &Scope::default());
        let i = get(&before, "git_identity");
        assert_eq!(i.state, State::Missing);
        assert!(i.detail.contains("처음 설정"), "{i:?}");
        let after = check(&env, &f, &in_repo(&repo));
        let i = get(&after, "git_identity");
        assert_eq!(i.state, State::Ok, "{i:?}");
        assert!(i.url.is_empty());
        assert!(
            !i.detail.contains("커밋") && !i.detail.contains("git"),
            "{i:?}"
        );
        let calls = f.calls.lock().unwrap().clone();
        assert!(
            calls.contains(&format!(
                "git -C {} var GIT_AUTHOR_IDENT false",
                repo.display()
            )),
            "{calls:?}"
        );
        let none = Fake {
            calls: Mutex::new(Vec::new()),
            answer: |_, args| match args {
                ["--version"] => Ran::Exit(0, None),
                _ => Ran::Exit(128, None),
            },
        };
        let v = check(&env, &none, &in_repo(&repo));
        let i = get(&v, "git_identity");
        assert_eq!(i.state, State::Missing);
        assert!(!i.detail.contains("처음 설정의"), "{i:?}");
        assert!(i.url.is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn 설치와_로그인을_붙이고_오류와_확인_못_함을_나눈다() {
        let (_tmp, dir) = temp("붙이기");
        let inst = dir.join("설치 프로그램");
        std::fs::create_dir_all(&inst).unwrap();
        std::fs::write(inst.join("winget.exe"), b"").unwrap();
        std::fs::write(inst.join("powershell.exe"), b"").unwrap();
        std::fs::write(dir.join("winget.cmd"), b"").unwrap();
        let env = Env {
            test_installers: Some(inst.clone()),
            ..env_with(dir.as_os_str(), Some(dir.join("없는 appdata")))
        };
        let f = Fake {
            calls: Mutex::new(Vec::new()),
            answer: |_, _| Ran::Exit(0, None),
        };
        let v = check(&env, &f, &Scope::default());
        let id = get(&v, "git_identity");
        assert_eq!((id.state, id.required), (State::Unknown, true));
        assert!(!id.can_set && id.install.is_none());
        for t in ["git", "claude", "codex", "gh", "glab"] {
            let i = get(&v, t);
            assert_eq!(i.state, State::Missing, "{t}");
            let p = i
                .install
                .as_ref()
                .unwrap_or_else(|| panic!("{t}: 설치 없음"));
            assert!(p.blocked.is_none(), "{t}");
            assert!(i.login.is_none(), "{t}");
        }
        assert!(v.iter().all(|i| i.state != State::Error));

        for n in ["git.exe", "gh.exe", "glab.exe", "codex.exe", "claude.exe"] {
            std::fs::write(dir.join(n), b"").unwrap();
        }
        let svc = dir.join("결제 코드");
        let other = dir.join("배송 코드");
        std::fs::create_dir_all(&svc).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let g = Fake {
            calls: Mutex::new(Vec::new()),
            answer: |name, args| match (name, args) {
                ("gh", ["--version"]) => Ran::Exit(2, None),
                (_, ["--version"]) => Ran::Exit(0, Some("1".into())),
                ("claude", _) => Ran::Failed("15초 안에 끝나지 않았습니다".into()),
                ("glab", _) => Ran::Exit(1, None),
                ("codex", _) => Ran::Exit(1, None),
                ("git", ["-C", d, ..]) if d.ends_with("결제 코드") => Ran::Exit(128, None),
                ("git", _) => Ran::Exit(0, None),
                _ => Ran::Failed("?".into()),
            },
        };
        let scope = Scope {
            repo: Some(dir.clone()),
            services: vec![
                ("결제".into(), svc.clone()),
                ("배송".into(), other.clone()),
                ("없는 폴더".into(), dir.join("없음")),
            ],
        };
        let v = check(&env, &g, &scope);
        assert_eq!(get(&v, "gh").state, State::Error);
        assert_eq!(get(&v, "claude").state, State::Error);
        assert!(get(&v, "claude").login.is_none());
        let glab = get(&v, "glab");
        assert_eq!((glab.state, glab.required), (State::Unknown, false));
        assert!(glab.login.is_some());
        assert_eq!(get(&v, "codex").state, State::Login);
        assert_eq!(get(&v, "git_identity").state, State::Ok);
        let code: Vec<&Item> = v.iter().filter(|i| i.id == "code_identity").collect();
        assert_eq!(code.len(), 1, "{code:?}");
        assert_eq!(code[0].service.as_deref(), Some("결제"));
        assert!(code[0].can_set && code[0].url.is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn 가짜_도구를_실제로_띄워_판과_끝_코드를_본다() {
        let (_tmp, dir) = temp("실제");
        std::fs::write(
            dir.join("gh.cmd"),
            "@echo off\r\nif \"%1\"==\"--version\" (echo   gh version 9.9.9 fake& echo second line& exit /b 0)\r\n\
             echo Token: gho_xxxxxxxx\r\nexit /b 1\r\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("느린 도구.cmd"),
            "@echo off\r\nping -n 30 127.0.0.1 >nul\r\n",
        )
        .unwrap();
        let env = env_with(dir.as_os_str(), None);
        let gh = env.which("gh").unwrap();
        assert_eq!(
            System.run(&gh, &["--version"], true),
            Ran::Exit(0, Some("gh version 9.9.9 fake".into()))
        );
        assert_eq!(
            System.run(&gh, &["auth", "status"], false),
            Ran::Exit(1, None)
        );
        let t = Instant::now();
        let slow = dir.join("느린 도구.cmd");
        let r = run_with(&slow, &[], true, Duration::from_millis(800));
        assert!(matches!(r, Ran::Failed(_)), "{r:?}");
        assert!(t.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn 영어_화면_말에서_점검표는_영어로_보인다() {
        let (_top, dir) = temp("영어");
        fake_tool(&dir, "git", ".exe");
        let env = env_with(dir.as_os_str(), None);
        let run = Fake {
            calls: Mutex::new(Vec::new()),
            answer: |_, _| Ran::Exit(0, Some("git version 2.50".into())),
        };
        dendra_core::lang::with(dendra_core::lang::Lang::En, || {
            let v = git(&env, &run, &Scope::default());
            assert_eq!((v[0].id, v[0].state), ("git", State::Ok));
            assert_eq!(
                v[0].detail,
                "Keeps the history of cards and company knowledge."
            );
            assert_eq!((v[1].id, v[1].name), ("git_identity", "Commit name"));
            assert_eq!(
                v[1].detail,
                "This name is recorded when cards and company knowledge change."
            );
            let c = codex(&env, &run);
            assert_eq!((c.id, c.state), ("codex", State::Missing));
            assert_eq!(c.detail, "OpenAI agent. Not needed if you do not use it.");
            assert_eq!(c.install.as_ref().unwrap().label, "Install");
        });
    }
}
